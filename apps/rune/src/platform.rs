use crate::engine::{Inbox, Notice};

#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod android;
#[cfg(target_os = "android")]
pub use android::{
    clear_widget, connect_controls, live_updates_allowed, open_settings, passkey, publish_controls,
    save_widget,
};
#[cfg(all(target_os = "android", feature = "android-voice"))]
pub use android::{current_host, open_ask, open_nano_settings, stop_voice, voice_reply};
#[cfg(target_os = "ios")]
#[allow(unsafe_code)]
mod ios;
#[cfg(target_os = "ios")]
pub use ios::{exclude_journal_from_backup, open_settings, passkey};

#[cfg(target_os = "ios")]
pub static APPLE_PUSH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const CANCELLED: &str = "Passkey cancelled or unavailable. Try again or use an email link.";

#[cfg(target_arch = "wasm32")]
pub use crate::browser::{Autofill, chime, install, installation};

/// Settings asks this at run time instead of using `cfg`, so one machine can
/// compile, test and preview what every OS adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Ios,
    Android,
    Browser,
    Desktop,
}

impl Os {
    pub const CURRENT: Self = if cfg!(target_os = "ios") {
        Self::Ios
    } else if cfg!(target_os = "android") {
        Self::Android
    } else if cfg!(target_arch = "wasm32") {
        Self::Browser
    } else {
        Self::Desktop
    };
}

#[cfg(any(target_os = "ios", target_os = "android"))]
static TIMERS_ALLOWED: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);

#[cfg(any(target_os = "ios", target_os = "android"))]
static REMINDERS_ALLOWED: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);

#[cfg(any(target_os = "ios", target_os = "android"))]
pub fn set_reminders_allowed(allowed: bool) {
    if let Ok(mut slot) = REMINDERS_ALLOWED.lock() {
        *slot = Some(allowed);
    }
}

#[cfg(all(any(target_os = "ios", target_os = "android"), not(test)))]
pub fn reminders_allowed() -> Option<bool> {
    REMINDERS_ALLOWED.lock().ok().and_then(|slot| *slot)
}

// The host can answer before Rune is ready for a notice, so Rune reads it.
#[cfg(any(target_os = "ios", target_os = "android"))]
pub fn set_timers_allowed(allowed: bool) {
    if let Ok(mut slot) = TIMERS_ALLOWED.lock() {
        *slot = Some(allowed);
    }
}

#[cfg(all(any(target_os = "ios", target_os = "android"), not(test)))]
pub fn timers_allowed() -> Option<bool> {
    TIMERS_ALLOWED.lock().ok().and_then(|slot| *slot)
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn open_settings() -> Option<()> {
    None
}

#[cfg(not(all(target_os = "android", feature = "android-voice")))]
pub fn open_ask() -> Option<()> {
    None
}

#[cfg(not(all(target_os = "android", feature = "android-voice")))]
pub fn open_nano_settings() -> Option<()> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
pub fn installation() -> String {
    String::new()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn install() {}

pub fn next_prompt() -> i64 {
    use std::sync::atomic::{AtomicI64, Ordering};
    static NEXT: AtomicI64 = AtomicI64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[cfg(target_os = "android")]
use android as mobile;
#[cfg(target_os = "ios")]
use ios as mobile;

#[cfg(any(target_os = "android", target_os = "ios"))]
static PICKER: std::sync::Mutex<Option<(i64, Inbox)>> = std::sync::Mutex::new(None);

#[cfg(any(target_os = "android", target_os = "ios"))]
fn picked(id: i64, value: Option<String>) {
    let pending = PICKER
        .lock()
        .ok()
        .and_then(|mut slot| slot.take_if(|(request, _)| *request == id));
    if let Some((_, inbox)) = pending {
        inbox.deliver(Notice::Picked(id, value));
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn pick(id: i64, label: &str, value: &str, max: Option<&str>, inbox: Inbox) -> Option<()> {
    *PICKER.lock().ok()? = Some((id, inbox));
    let result = mobile::pick(id, label, value, max);
    if result.is_none() {
        picked(id, None);
    }
    result
}

#[cfg(target_arch = "wasm32")]
pub fn pick(id: i64, label: &str, value: &str, max: Option<&str>, inbox: Inbox) -> Option<()> {
    // showPicker needs the original user activation, before the first await.
    let selection = crate::browser::pick(label, value, max).ok()?;
    wasm_bindgen_futures::spawn_local(async move {
        let value = wasm_bindgen_futures::JsFuture::from(selection)
            .await
            .ok()
            .and_then(|v| v.as_string());
        inbox.deliver(Notice::Picked(id, value));
    });
    Some(())
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub fn pick(id: i64, _: &str, _: &str, _: Option<&str>, inbox: Inbox) -> Option<()> {
    inbox.deliver(Notice::Picked(id, None));
    None
}

#[cfg(any(target_os = "ios", target_os = "android"))]
pub struct Autofill {
    pub id: i64,
}

#[cfg(any(target_os = "ios", target_os = "android"))]
impl Autofill {
    pub fn start(web: url::Url, inbox: Inbox) -> Self {
        let id = next_prompt();
        std::thread::spawn(move || {
            if let Some(options) = pollster::block_on(crate::api::Api::autofill(web)) {
                inbox.deliver(Notice::AutofillOptions(id, options));
            }
        });
        Self { id }
    }

    pub fn present(&self, options: String, inbox: Inbox) {
        mobile::suggest(self.id, options, inbox);
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
impl Drop for Autofill {
    fn drop(&mut self) {
        mobile::dismiss(self.id);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn chime() {
    std::thread::spawn(|| {
        let samples = (0..7200)
            .map(|i| {
                let t = i as f32 / 48000.;
                (t * 880. * std::f32::consts::TAU).sin() * 0.1 * (-38. * t).exp()
            })
            .collect();
        if let Ok(clip) = rune::AudioClip::from_pcm_f32(48000, 1, samples)
            && let Ok(player) = rune::AudioClipPlayer::open(clip)
        {
            player.play();
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    });
}

#[cfg(target_arch = "wasm32")]
pub fn passkey(register: bool, options: String, inbox: Inbox) {
    wasm_bindgen_futures::spawn_local(async move {
        let result = crate::browser::passkey(register, &options)
            .await
            .ok()
            .and_then(|value| value.as_string())
            .ok_or_else(|| CANCELLED.to_owned());
        inbox.deliver(Notice::Credential(result));
    });
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub fn passkey(_: bool, _: String, inbox: Inbox) {
    inbox.deliver(Notice::Credential(Err(CANCELLED.to_owned())));
}
