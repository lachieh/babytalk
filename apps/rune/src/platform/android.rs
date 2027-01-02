//! JNI exports are called by BubsieActivity. Only a weak reference survives
//! onCreate, so a recreated Activity replaces the old one without a leak.
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use super::CANCELLED;
use crate::engine::{Inbox, Notice};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject, JString, JValue, WeakRef},
    sys::jboolean,
};

static JVM: OnceLock<JavaVM> = OnceLock::new();
static ACTIVITY: Mutex<Option<WeakRef>> = Mutex::new(None);
static PENDING: Mutex<Option<Prompt>> = Mutex::new(None);

struct Prompt {
    id: i64,
    inbox: Inbox,
    conditional: bool,
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_BubsieActivity_bindActivity(
    env: JNIEnv,
    activity: JObject,
) {
    if let Ok(vm) = env.get_java_vm() {
        let _ = JVM.set(vm);
    }
    if let Ok(mut slot) = ACTIVITY.lock() {
        *slot = env.new_weak_ref(activity).ok().flatten();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_BubsieActivity_finishPasskey(
    mut env: JNIEnv,
    _: JObject,
    id: i64,
    value: JString,
    error: JString,
) {
    let mut read = |s: &JString| {
        if s.is_null() {
            None
        } else {
            env.get_string(s).ok().map(String::from)
        }
    };
    complete(
        id,
        read(&value).ok_or_else(|| read(&error).unwrap_or_else(|| CANCELLED.to_owned())),
    );
}

fn take(id: i64) -> Option<Prompt> {
    PENDING
        .lock()
        .ok()
        .and_then(|mut slot| slot.take_if(|p| p.id == id))
}

fn complete(id: i64, response: Result<String, String>) {
    let Some(prompt) = take(id) else { return };
    if prompt.conditional {
        if let Ok(response) = response {
            prompt.inbox.deliver(Notice::Autofilled(id, response));
        }
    } else {
        prompt.inbox.deliver(Notice::Credential(response));
    }
}

fn with_activity(call: impl FnOnce(&mut JNIEnv, JObject) -> jni::errors::Result<()>) -> Option<()> {
    let activity = ACTIVITY.lock().ok()?.clone()?;
    let mut env = JVM.get()?.attach_current_thread().ok()?;
    let result = env.with_local_frame(8, |env| -> jni::errors::Result<bool> {
        let Some(host) = activity.upgrade_local(env)? else {
            return Ok(false);
        };
        call(env, host)?;
        Ok(true)
    });
    if result.is_err() {
        let _ = env.exception_clear();
    }
    result.ok()?.then_some(())
}

pub fn pick(id: i64, label: &str, value: &str, max: Option<&str>) -> Option<()> {
    with_activity(|env, host| {
        let label = env.new_string(label)?;
        let value = env.new_string(value)?;
        let max = max
            .map(|s| env.new_string(s))
            .transpose()?
            .unwrap_or_default();
        env.call_method(
            host,
            "showPicker",
            "(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Long(id),
                JValue::Object(&label),
                JValue::Object(&value),
                JValue::Object(&max),
            ],
        )?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_BubsieActivity_finishPicker(
    mut env: JNIEnv,
    _: JObject,
    id: i64,
    value: JString,
) {
    let value = if value.is_null() {
        None
    } else {
        env.get_string(&value).ok().map(String::from)
    };
    super::picked(id, value);
}

fn present(id: i64, register: bool, conditional: bool, options: Option<&str>) -> Option<()> {
    with_activity(|env, host| {
        let payload = match options {
            Some(options) => env.new_string(options)?,
            None => JString::default(),
        };
        env.call_method(
            host,
            "requestPasskey",
            "(JZZLjava/lang/String;)V",
            &[
                JValue::Long(id),
                JValue::Bool(register.into()),
                JValue::Bool(conditional.into()),
                JValue::Object(&payload),
            ],
        )?;
        Ok(())
    })
}

fn request(prompt: Prompt, register: bool, options: String) {
    let Prompt {
        id, conditional, ..
    } = prompt;
    let Ok(mut slot) = PENDING.lock() else {
        if !conditional {
            prompt
                .inbox
                .deliver(Notice::Credential(Err(CANCELLED.to_owned())));
        }
        return;
    };
    *slot = Some(prompt);
    drop(slot);
    if present(id, register, conditional, Some(&options)).is_none() {
        complete(id, Err(CANCELLED.to_owned()));
    }
}

pub fn passkey(register: bool, options: String, inbox: Inbox) {
    request(
        Prompt {
            id: super::next_prompt(),
            inbox,
            conditional: false,
        },
        register,
        options,
    );
}

pub fn suggest(id: i64, options: String, inbox: Inbox) {
    request(
        Prompt {
            id,
            inbox,
            conditional: true,
        },
        false,
        options,
    );
}

pub fn dismiss(id: i64) {
    if take(id).is_some() {
        let _ = present(id, false, true, None);
    }
}

pub fn open_settings() -> Option<()> {
    open("openNotificationSettings")
}

#[cfg(feature = "android-voice")]
pub fn open_ask() -> Option<()> {
    open("openAsk")
}

#[cfg(feature = "android-voice")]
pub fn open_nano_settings() -> Option<()> {
    open("openNanoSettings")
}

fn open(method: &str) -> Option<()> {
    with_activity(|env, host| {
        env.call_method(host, method, "()V", &[])?;
        Ok(())
    })
}

static CONTROL_CLASS: OnceLock<GlobalRef> = OnceLock::new();
static CONTROLS: Mutex<Option<Inbox>> = Mutex::new(None);

pub fn connect_controls(inbox: Inbox) {
    if let Ok(mut slot) = CONTROLS.lock() {
        *slot = Some(inbox);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_Controls_bind(env: JNIEnv, controls: JObject) {
    // Resolve with the app class loader before any native worker attaches.
    if CONTROL_CLASS.get().is_none()
        && let Ok(class) = env
            .get_object_class(controls)
            .and_then(|class| env.new_global_ref(class))
    {
        let _ = CONTROL_CLASS.set(class);
    }
    if let Ok(vm) = env.get_java_vm() {
        let _ = JVM.set(vm);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_Controls_send(
    mut env: JNIEnv,
    _: JObject,
    command: JString,
) {
    if let Ok(value) = env.get_string(&command)
        && let Some(inbox) = CONTROLS.lock().ok().and_then(|slot| slot.clone())
    {
        inbox.deliver(Notice::Control(value.into()));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_Controls_remindersAllowed(
    _: JNIEnv,
    _: JObject,
    allowed: jboolean,
) {
    super::set_reminders_allowed(allowed != 0);
    if let Some(inbox) = CONTROLS.lock().ok().and_then(|slot| slot.clone()) {
        inbox.wake();
    }
}

static LIVE_UPDATES_ALLOWED: AtomicBool = AtomicBool::new(false);

pub fn live_updates_allowed() -> bool {
    LIVE_UPDATES_ALLOWED.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_Controls_timersAllowed(
    _: JNIEnv,
    _: JObject,
    allowed: jboolean,
    live_updates: jboolean,
) {
    LIVE_UPDATES_ALLOWED.store(live_updates != 0, Ordering::Relaxed);
    super::set_timers_allowed(allowed != 0);
    if let Some(inbox) = CONTROLS.lock().ok().and_then(|slot| slot.clone()) {
        inbox.wake();
    }
}

pub fn publish_controls(data: &str) {
    call_controls(|env, class| {
        let value = env.new_string(data)?;
        env.call_static_method(
            class,
            "update",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&value)],
        )?;
        Ok(())
    });
}

#[cfg(feature = "android-voice")]
pub fn stop_voice() {
    call_controls(|env, class| {
        env.call_static_method(class, "stopVoice", "()V", &[])?;
        Ok(())
    });
}

fn call_controls(call: impl FnOnce(&mut JNIEnv, &GlobalRef) -> jni::errors::Result<()>) {
    let Some(class) = CONTROL_CLASS.get() else {
        return;
    };
    let Some(vm) = JVM.get() else { return };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let result = env.with_local_frame(4, |env| call(env, class));
    if result.is_err() {
        let _ = env.exception_clear();
    }
}

pub fn clear_widget(inbox: &Inbox) {
    save_widget(inbox, "null");
}

pub fn save_widget(inbox: &Inbox, snapshot: &str) {
    let Ok(current) = CONTROLS.lock() else {
        return;
    };
    if !current.as_ref().is_some_and(|host| host.same_host(inbox)) {
        return;
    }
    call_controls(|env, class| {
        let value = env.new_string(snapshot)?;
        env.call_static_method(
            class,
            "saveWidget",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&value)],
        )?;
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_RustCore_tokens<'a>(
    env: JNIEnv<'a>,
    _: JObject<'a>,
) -> JString<'a> {
    env.new_string(crate::ui::tokens()).unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bubsie_mobile_RustCore_present<'a>(
    mut env: JNIEnv<'a>,
    _: JObject<'a>,
    facts: JString<'a>,
    now: i64,
    seen: i64,
    hidden: jni::sys::jboolean,
) -> JString<'a> {
    let facts: Option<String> = if facts.is_null() {
        None
    } else {
        env.get_string(&facts).ok().map(Into::into)
    };
    let view = crate::app::present(facts.as_deref(), now, seen, hidden != 0);
    env.new_string(view).unwrap_or_default()
}

#[cfg(feature = "android-voice")]
mod voice;
#[cfg(feature = "android-voice")]
pub use voice::{current_host, voice_reply};
