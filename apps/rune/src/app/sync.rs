use std::time::Duration;

use chrono::{TimeDelta, Utc};
use rune::{ColorScheme, Tx, Waker};

#[cfg(any(test, target_os = "ios", target_os = "android"))]
use super::TimerGap;
use super::{Page, Period, Setting, State, Transfer};
use crate::{
    api::{Error, Reply, Request},
    engine::{Engine, Notice},
    journal::{Change, update_snapshot},
    model::{Id, Instant, Profile, Theme, dark_mode, local_day},
    storage::{Local, Vault},
};

#[cfg(test)]
#[path = "timer_transition_tests.rs"]
mod timer_transition_tests;

impl Request {
    pub(super) fn changes_session(&self) -> bool {
        matches!(
            self,
            Self::SignOut
                | Self::DeleteAccount(_)
                | Self::SaveServer(_)
                | Self::Verify(_)
                | Self::VerifyCode { .. }
                | Self::Demo { .. }
                | Self::FinishPairing(_)
                | Self::FinishPasskey {
                    register: false,
                    ..
                }
        )
    }

    fn foreground(&self) -> bool {
        #[cfg(any(test, target_os = "android", target_os = "ios"))]
        if matches!(self, Self::TimerPush(..) | Self::TimerDelivery(_)) {
            return false;
        }
        #[cfg(any(test, all(target_os = "android", feature = "android-voice")))]
        if matches!(self, Self::VoiceHistory { .. }) {
            return false;
        }
        !matches!(
            self,
            Self::Recent(_)
                | Self::Range { .. }
                | Self::Growth(_)
                | Self::Write(..)
                | Self::Profile
                | Self::Passkeys
                | Self::Poll(_)
                | Self::CheckRedirect(_)
        )
    }
}

impl State {
    pub fn setup(&mut self, wake: Waker) {
        if self.page != Page::Loading || self.engine.is_some() {
            return;
        }
        #[cfg(target_os = "ios")]
        if super::shortcuts::background::attach(self, wake.clone()) {
            return;
        }
        let Some(vault) = Vault::system() else {
            self.startup_wake = Some(wake);
            self.warn("Bubsie couldn’t open device storage. Unlock your device and try again.");
            return;
        };
        #[cfg(target_arch = "wasm32")]
        {
            let incoming = crate::browser::incoming();
            if super::links::has_destination(&incoming) {
                self.pending_link = Some(incoming);
            }
        }
        self.start_engine(vault, wake);
    }

    pub(super) fn start_engine(&mut self, vault: Vault, wake: Waker) {
        let engine = Engine::new(vault, wake);
        #[cfg(target_arch = "wasm32")]
        crate::browser::listen(engine.inbox.clone());
        #[cfg(target_os = "android")]
        crate::platform::connect_controls(engine.inbox.clone());
        self.engine = Some(engine);
        self.enqueue(Request::Restore);
        self.dispatch();
    }

    pub fn busy(&self) -> bool {
        self.credential.is_some()
            || self.current.as_ref().is_some_and(Request::foreground)
            || self.requests.iter().any(Request::foreground)
    }

    pub fn can_retry_startup(&self) -> bool {
        self.current.is_none() && self.requests.is_empty() && !self.saving
    }

    pub fn recovering(&self) -> bool {
        self.recovery_owner.is_some()
    }

    pub fn submit(&mut self, request: Request) {
        if self.busy() {
            return;
        }
        self.error = None;
        self.requests.push_front(request);
    }

    pub fn enqueue(&mut self, request: Request) {
        let same = |r: &Request| match (r, &request) {
            #[cfg(any(test, target_os = "android", target_os = "ios"))]
            (Request::TimerDelivery(a), Request::TimerDelivery(b)) => a == b,
            (Request::Profile, Request::Profile) | (Request::Passkeys, Request::Passkeys) => true,
            (Request::Recent(a), Request::Recent(b)) | (Request::Growth(a), Request::Growth(b)) => {
                a == b
            }
            (Request::Poll(a), Request::Poll(b))
            | (Request::CheckRedirect(a), Request::CheckRedirect(b)) => a == b,
            _ => false,
        };
        if !self.current.as_ref().is_some_and(same) && !self.requests.iter().any(same) {
            self.requests.push_back(request);
        }
    }

    pub fn persist(&mut self) {
        let Some(engine) = &self.engine else { return };
        self.revision += 1;
        self.saving = true;
        self.unsaved = !engine.store(
            self.revision,
            Local {
                web: Some(self.web.clone()),
                owner: self.owner.clone().or_else(|| self.recovery_owner.clone()),
                journal: self.journal.snapshot(),
                voice_off: self.voice_off,
                #[cfg(not(target_arch = "wasm32"))]
                suspended: self.suspended.clone(),
            },
        );
    }

    fn dispatch(&mut self) {
        if self.current.is_some() {
            return;
        }
        #[cfg(any(test, all(target_os = "android", feature = "android-voice")))]
        while let Some(Request::VoiceHistory { ticket, .. }) = self.requests.front()
            && !super::shortcuts::bridge::history::active(*ticket, self)
        {
            self.requests.pop_front();
        }
        let Some(engine) = &self.engine else { return };
        let front = self.requests.front();
        // A failed save still blocks sync, but a confirmed sign-out can
        // discard local changes once the file writer has finished.
        if self.saving && front.is_some_and(Request::changes_session) {
            return;
        }
        let request = if front.is_some_and(Request::foreground) {
            self.requests.pop_front()
        } else if self.owner.is_some()
            && !self.saving
            && !self.unsaved
            && let Some(change) = self.journal.ready(self.now)
        {
            Some(Request::Write(Box::new(change.clone()), self.now))
        } else {
            self.requests.pop_front()
        };
        if let Some(request) = request {
            engine.start(request.clone());
            self.current = Some(request);
        }
    }

    pub fn poll(&mut self, _: f64, tx: &mut Tx) -> bool {
        if self.engine.is_none() {
            #[cfg(all(target_os = "ios", not(test)))]
            super::shortcuts::bridge::reject_pending();
            return false;
        }
        let previous = self.now;
        #[cfg(all(target_os = "ios", not(test)))]
        let previous_home = self.home_read();
        self.now = self.journal.corrected(Utc::now());
        let mut changed = false;
        #[cfg(all(target_os = "android", not(test)))]
        {
            let allowed = crate::platform::live_updates_allowed();
            changed |= self.live_updates_allowed != allowed;
            self.live_updates_allowed = allowed;
        }
        #[cfg(all(any(target_os = "ios", target_os = "android"), not(test)))]
        {
            #[cfg(target_os = "ios")]
            {
                self.apple_push_supported =
                    crate::platform::APPLE_PUSH.load(std::sync::atomic::Ordering::Relaxed);
            }
            let allowed = crate::platform::timers_allowed();
            changed |= self.timers_allowed != allowed;
            self.timers_allowed = allowed;
        }
        // Discard late replies before draining the inbox on a hidden phone.
        if !self.observation_enabled(tx) {
            self.live = Default::default();
        }
        while let Some(notice) = self.engine.as_ref().and_then(Engine::take) {
            match notice {
                Notice::Picked(id, value) => {
                    self.picked(id, value);
                    changed = true;
                }
                #[cfg(target_os = "android")]
                Notice::Control(command) => {
                    if let Some(config) = command.strip_prefix("timer-push:") {
                        self.register_push(config);
                        changed = true;
                        continue;
                    }
                    let done = self.control(&command);
                    changed |= done;
                    self.control_receipts.push((command, done));
                }
                #[cfg(target_arch = "wasm32")]
                Notice::Browser(event) => {
                    match event.as_str() {
                        "online" => self.network_changed(true),
                        "deletion-pending" => {
                            if matches!(self.current, Some(Request::DeleteAccount(_))) {
                                let pending = self.current.take();
                                self.signed_out();
                                self.current = pending;
                                self.page = Page::Loading;
                            }
                        }
                        "session-changed" => {
                            if !self.recovering() {
                                self.expired();
                            }
                        }
                        "installation" => {}
                        "transfer-unconfirmed" => self.warn(
                            "This station is ready. Scan the code again on your phone to finish pairing.",
                        ),
                        "installation-error" => self
                            .warn("Couldn’t install Bubsie. Try again from your browser’s menu."),
                        "storage-error" => {
                            self.warn("Couldn’t read another tab’s unsaved entries. Try reloading.")
                        }
                        "recover" => self.recover_entries(),
                        "offline" => self.network_changed(false),
                        "back" => {
                            self.back();
                        }
                        url => self.open_link(url),
                    }
                    self.published = None;
                    changed = true;
                }
                Notice::Stored(revision, success) => changed |= self.saved(revision, success),
                #[cfg(any(target_os = "ios", target_os = "android"))]
                Notice::AutofillOptions(id, options) => {
                    if self.can_autofill()
                        && let Some(offer) = self.autofill.as_ref().filter(|o| o.id == id)
                        && let Some(engine) = &self.engine
                    {
                        offer.present(options, engine.inbox.clone());
                    }
                }
                #[cfg(any(target_arch = "wasm32", target_os = "ios", target_os = "android"))]
                Notice::Autofilled(id, response) => {
                    if self.can_autofill() && self.autofill.as_ref().is_some_and(|o| o.id == id) {
                        self.submit(Request::FinishPasskey {
                            register: false,
                            response,
                            nickname: None,
                        });
                        changed = true;
                    }
                }
                Notice::Credential(result) => {
                    if let Some(register) = self.credential.take() {
                        match result {
                            Ok(response) => self.submit(Request::FinishPasskey {
                                register,
                                response,
                                nickname: self.fields.optional("nickname"),
                            }),
                            Err(message) => self.warn(message),
                        }
                        changed = true;
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                Notice::Clock(offset) => {
                    if self.owner.is_some()
                        && (self.journal.clock_offset_ms.abs_diff(offset) > 1500
                            || offset == 0 && self.journal.clock_offset_ms != 0)
                    {
                        self.journal.clock_offset_ms = offset;
                        self.persist();
                    }
                }
                Notice::Observed(id, result) => {
                    changed |= self.observed(id, *result, tx);
                }
                Notice::Response(result) => {
                    if let Some(request) = self.current.take() {
                        if std::mem::take(&mut self.read_superseded)
                            && !matches!(*result, Err(Error::Expired))
                        {
                            if let Request::Range { baby, .. } = request
                                && self.journal.selected == Some(baby)
                                && self.reading
                                && !self
                                    .requests
                                    .iter()
                                    .any(|r| matches!(r, Request::Range { .. }))
                            {
                                self.fetch_range();
                            }
                            continue;
                        }
                        match *result {
                            Ok(reply) => {
                                changed |= self.offline || self.server_outdated;
                                self.offline = false;
                                self.server_outdated = false;
                                let profile_read = matches!(
                                    request,
                                    Request::Profile
                                        | Request::Archive(..)
                                        | Request::SaveBaby { .. }
                                );
                                let updated = self.respond(request, reply, tx);
                                if profile_read && updated {
                                    self.live.profile_changed();
                                }
                                changed |= updated;
                            }
                            Err(error) => {
                                self.failed(request, error);
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
        #[cfg(all(any(target_os = "ios", target_os = "android"), not(test)))]
        {
            let allowed = crate::platform::reminders_allowed();
            changed |= self.reminders_allowed != allowed;
            self.reminders_allowed = allowed;
        }
        #[cfg(any(target_arch = "wasm32", target_os = "ios", target_os = "android"))]
        if !self.can_autofill() {
            self.autofill = None;
        } else if self.autofill.is_none()
            && (cfg!(target_arch = "wasm32") || self.fields.read("email").focused)
            && let Some(engine) = &self.engine
        {
            self.autofill = Some(crate::platform::Autofill::start(
                self.web.clone(),
                engine.inbox.clone(),
            ));
        }
        let scheme = match self.journal.prefs.appearance() {
            Theme::Light => ColorScheme::Light,
            Theme::Dark => ColorScheme::Dark,
            Theme::Auto if dark_mode(Theme::Auto, self.now, false) => ColorScheme::Dark,
            Theme::Auto => ColorScheme::System,
        };
        if self.appearance != Some(scheme) {
            tx.set_color_scheme(scheme);
            #[cfg(target_arch = "wasm32")]
            crate::browser::appearance(match scheme {
                ColorScheme::Light => "light",
                ColorScheme::Dark => "dark",
                _ => "light dark",
            });
            self.appearance = Some(scheme);
            changed = true;
        }
        let hold = self.journal.prefs.station && self.owner.is_some();
        if hold != self.hold_screen {
            tx.set_keep_awake(hold);
            self.hold_screen = hold;
        }
        if self.delete_until.is_some_and(|until| self.now >= until) {
            self.delete_until = None;
            changed = true;
        }
        if self.toast.as_ref().is_some_and(|t| self.now >= t.until) {
            self.toast = None;
            changed = true;
        }
        if self.now < previous - TimeDelta::seconds(2)
            || self.now > previous + TimeDelta::minutes(1)
        {
            self.focused(true);
        }
        if let Some((id, deadline)) = self.waiting_for_recent
            && self.now >= deadline
        {
            self.finish_recent(id);
            self.offline = true;
            changed = true;
        }
        if self.owner.is_some() && self.now >= self.next_refresh {
            self.refresh();
        }
        if self.now >= self.next_poll {
            changed |= self.poll_device();
        }
        #[cfg(all(target_os = "ios", not(test)))]
        {
            let publish = changed || previous_home != self.home_read();
            changed |= super::shortcuts::bridge::poll(self, publish);
        }
        #[cfg(all(target_os = "android", feature = "android-voice"))]
        if self
            .engine
            .as_ref()
            .is_some_and(|engine| crate::platform::current_host(&engine.inbox))
        {
            changed |= super::shortcuts::bridge::poll(self, changed);
        }
        #[cfg(target_os = "android")]
        if let Some(engine) = &self.engine
            && self.recovering()
        {
            crate::platform::clear_widget(&engine.inbox);
        } else if !self.widget_loading()
            && (changed || self.now.timestamp() != previous.timestamp() || self.saving)
            && let Some(engine) = &self.engine
        {
            let snapshot = serde_json::to_string(&self.widget()).unwrap_or_default();
            crate::platform::save_widget(&engine.inbox, &snapshot);
        }
        #[cfg(any(test, target_os = "android", target_os = "ios"))]
        if tx.window_visible() && self.offer_delivery() {
            changed = true;
        }
        self.dispatch();
        self.observe_household(tx);
        #[cfg(target_os = "android")]
        if self.page != Page::Loading
            && self.waiting_for_recent.is_none()
            && !self.saving
            && !self.unsaved
        {
            // Keep Android's expedited job until all the current household
            // reads finish and the refreshed journal has been persisted.
            let mut receipts = std::mem::take(&mut self.control_receipts);
            if self.current.is_some() || !self.requests.is_empty() {
                let (waiting, done) = receipts
                    .into_iter()
                    .partition(|(command, _)| command == "timer-wake");
                self.control_receipts = waiting;
                receipts = done;
            }
            crate::platform::publish_controls(&self.control_update(&receipts).to_string());
        }
        // Android ticks the notification chronometer without waking the app.
        let clock = if !tx.window_visible() && self.os == crate::platform::Os::Android {
            None
        } else {
            self.visible_clock(previous)
        };
        let live = clock == Some(1)
            || self.waiting_for_recent.is_some()
            || self.redirect_deadline.is_some()
            || self.toast.is_some()
            || !self.journal.outbox.is_empty();
        let seconds = if live { 1 } else { 10 };
        tx.wake_after(Duration::from_millis(
            (seconds * 1000 - self.now.timestamp_millis().rem_euclid(seconds * 1000)) as u64,
        ));
        #[cfg(target_arch = "wasm32")]
        self.publish_location();
        // Retry deadlines still wake the engine while static screens are idle.
        changed
            || clock.is_some_and(|interval| {
                self.now.timestamp().div_euclid(interval)
                    != previous.timestamp().div_euclid(interval)
            })
            || (self.now.timestamp().div_euclid(60) != previous.timestamp().div_euclid(60)
                && self.today() != local_day(previous))
    }

    #[cfg(target_arch = "wasm32")]
    fn recover_entries(&mut self) {
        if self.owner.is_none() {
            return;
        }
        let recovered = match crate::browser::Recovered::read() {
            Ok(recovered) => recovered,
            Err(message) => return self.warn(message),
        };
        let unsent = recovered.unsent();
        let mut ids: std::collections::HashSet<_> =
            self.journal.outbox.iter().map(|entry| entry.id).collect();
        self.journal.outbox.extend(
            recovered
                .pending
                .into_iter()
                .filter(|entry| ids.insert(entry.id)),
        );
        if self.journal.import(&unsent, self.now) {
            self.warn(
                "Some entries don’t say which child they’re for. Check the ones marked Not saved, then tap Retry.",
            );
        }
        self.persist();
    }

    fn visible_clock(&self, previous: Instant) -> Option<i64> {
        match self.page {
            Page::Setting(Setting::Reminders) => Some(10),
            Page::Device if self.pairing.is_some() => Some(1),
            Page::DeleteAccount | Page::DeletionCode
                if self.deletion_resend_at.is_some_and(|end| end > previous) =>
            {
                Some(1)
            }
            Page::Mail
                if self
                    .last_link
                    .as_ref()
                    .is_some_and(|sent| sent.resend_at() > previous) =>
            {
                Some(1)
            }
            Page::Entry | Page::Measurement(_) if self.delete_until.is_some() => Some(1),
            Page::Entry
            | Page::Home
            | Page::Pump
            | Page::Station
            | Page::History
            | Page::StationSettings => {
                let running = self.journal.selected.is_some_and(|baby| {
                    self.journal
                        .recent
                        .get(&baby)
                        .is_some_and(|events| events.iter().any(|e| e.running()))
                        || self.journal.outbox.iter().any(|item| {
                            let e = item.change.event();
                            e.baby_id == baby && e.running()
                        })
                });
                Some(if running { 1 } else { 10 })
            }
            _ => None,
        }
    }

    #[cfg(any(target_arch = "wasm32", target_os = "ios", target_os = "android"))]
    fn can_autofill(&self) -> bool {
        self.page == Page::Login
            && self.owner.is_none()
            && !self.busy()
            && !self.advanced
            && self.login_server() == &self.web
    }

    fn poll_device(&mut self) -> bool {
        self.next_poll = self.now + TimeDelta::seconds(3);
        if self.page == Page::Device
            && let Some(link) = &self.pairing
        {
            if self.now >= link.expires_at {
                self.pairing = None;
                self.warn("This code expired. Request another code.");
                return true;
            }
            self.enqueue(Request::Poll(link.code.clone()));
        }
        if self.page == Page::Redirect
            && let Some(deadline) = self.redirect_deadline
        {
            if self.now >= deadline {
                self.redirect_deadline = None;
                self.warn("Your station didn’t connect. Check the address and try again.");
                return true;
            }
            if let Some(code) = self.code() {
                self.enqueue(Request::CheckRedirect(code));
            }
        }
        false
    }

    pub fn wake_replay(&mut self) {
        for op in &mut self.journal.outbox {
            if op.attempts > 0 || op.due > self.now + TimeDelta::seconds(5) {
                op.due = self.now;
            }
        }
        self.next_refresh = self.now;
    }

    #[cfg(any(target_os = "android", target_os = "ios", test))]
    pub fn replay_pending(&self) -> bool {
        self.owner.is_some()
            && (matches!(&self.current, Some(Request::Write(op, _)) if self.journal.active_child(&op.change))
                || self.journal.replayable().next().is_some())
    }

    pub fn focused(&mut self, focused: bool) {
        if focused {
            #[cfg(any(test, target_os = "android", target_os = "ios"))]
            self.check_delivery();
            self.wake_replay();
            self.next_poll = self.now;
        }
    }

    pub fn refresh(&mut self) {
        #[cfg(target_arch = "wasm32")]
        crate::browser::recover();
        self.next_refresh = self.now + TimeDelta::seconds(30);
        if let Some(baby) = self.journal.selected {
            self.enqueue(Request::Recent(baby));
            if self.page == Page::Growth {
                self.enqueue(Request::Growth(baby));
            }
            if self.page == Page::History && !self.reading {
                self.fetch_range();
            }
        }
        self.enqueue(Request::Profile);
        #[cfg(any(test, target_os = "ios", target_os = "android"))]
        self.refresh_timers();
    }

    #[cfg(any(test, target_os = "ios", target_os = "android"))]
    fn refresh_timers(&mut self) {
        let Some(profile) = &self.journal.profile else {
            return;
        };
        let babies: Vec<_> = profile.my_babies.iter().map(|baby| baby.id).collect();
        self.timer_gaps.retain(|id, _| babies.contains(id));
        self.requests
            .retain(|r| !matches!(r, Request::Recent(id) if !babies.contains(id)));
        for id in babies {
            self.enqueue(Request::Recent(id));
        }
    }

    pub fn retry(&mut self, id: Option<Id>) {
        #[cfg(all(target_os = "ios", not(test)))]
        if self.page == Page::Loading {
            super::shortcuts::bridge::reject_pending();
        }
        self.error = None;
        self.wake_replay();
        if self.recovering() {
            self.persist();
            return;
        }
        if self.page == Page::Loading && self.owner.is_none() {
            if let Some(wake) = self.startup_wake.take() {
                self.setup(wake);
            } else {
                self.submit(Request::Restore);
            }
            return;
        }
        self.journal.retry(id);
        self.persist();
        if self.owner.is_some() {
            self.refresh();
            if self.page == Page::Passkeys {
                self.enqueue(Request::Passkeys);
            }
        }
    }

    fn saved(&mut self, revision: u64, success: bool) -> bool {
        if revision != self.revision {
            return false;
        }
        self.saving = false;
        let changed = self.unsaved == success;
        self.unsaved = !success;
        if self.recovering() && success {
            self.journal.outbox.clear();
            self.recovery_owner = None;
            self.root(Page::Login);
            self.warn(Error::Expired.message());
            if let Some(link) = self.pending_link.take() {
                self.open_link(&link);
            }
            return true;
        }
        changed || self.recovering() || self.page == Page::Loading
    }

    // Expiration can arrive from a background read before the file writer
    // finishes. Hide the account immediately, but retain its unsaved outbox
    // until the latest snapshot succeeds or the caregiver discards it.
    fn expired(&mut self) {
        let recovery = self
            .owner
            .take()
            .filter(|_| (self.saving || self.unsaved) && !self.journal.outbox.is_empty());
        let pending = std::mem::take(&mut self.journal.outbox);
        self.signed_out();
        #[cfg(any(target_os = "android", test))]
        {
            self.account_gone = false;
        }
        if let Some(owner) = recovery {
            #[cfg(all(target_os = "ios", not(test)))]
            super::shortcuts::bridge::membership_changed(self);
            #[cfg(target_os = "android")]
            crate::platform::publish_controls(&self.control_update(&[]).to_string());
            self.page = Page::Loading;
            self.recovery_owner = Some(owner);
            self.journal.outbox = pending;
            self.unsaved = !self.saving;
        } else {
            self.warn(Error::Expired.message());
        }
    }

    pub(super) fn discard_recovery(&mut self) {
        self.signed_out();
        self.persist();
    }

    fn signed_out(&mut self) {
        let engine = self.engine.take();
        let web = self.web.clone();
        let (saving, revision) = (self.saving, self.revision);
        *self = Self {
            engine,
            web,
            saving,
            revision,
            #[cfg(not(target_arch = "wasm32"))]
            suspended: std::mem::take(&mut self.suspended),
            hold_screen: self.hold_screen,
            voice_off: self.voice_off,
            page: Page::Login,
            #[cfg(any(target_os = "android", test))]
            account_gone: true,
            ..Self::default()
        };
    }

    fn show_profile(&mut self, profile: Profile) {
        if self.owner.as_ref().is_none_or(|o| o.user != profile.me.id) {
            return;
        }
        let old = self.journal.selected;
        let family = profile.my_household.is_some();
        if let Page::Confirm(super::Confirm::ArchiveName(id) | super::Confirm::Archive(id)) =
            self.page
        {
            let previous = self
                .journal
                .profile
                .as_ref()
                .and_then(|p| p.my_babies.iter().find(|b| b.id == id));
            if previous.map(|b| &b.name)
                != profile
                    .my_babies
                    .iter()
                    .find(|b| b.id == id)
                    .map(|b| &b.name)
            {
                self.fields.set("archive-name", "");
                self.back();
            }
        }
        let changed = self.journal.profile.as_ref() != Some(&profile);
        let loading = self.page == Page::Loading;
        #[cfg(any(test, target_os = "ios", target_os = "android"))]
        for baby in &profile.my_babies {
            if loading
                || !self
                    .journal
                    .profile
                    .as_ref()
                    .is_some_and(|p| p.my_babies.iter().any(|b| b.id == baby.id))
            {
                self.timer_gaps.insert(baby.id, TimerGap::Unconfirmed);
            }
        }
        let removed = self.journal.profile.as_ref().is_some_and(|previous| {
            previous
                .my_babies
                .iter()
                .any(|old| !profile.my_babies.iter().any(|b| b.id == old.id))
        });
        self.journal.set_profile(profile);
        if removed {
            self.cached_ranges.retain(|period| {
                self.journal
                    .profile
                    .as_ref()
                    .is_some_and(|profile| profile.my_babies.iter().any(|b| b.id == period.baby))
            });
            self.requests.retain(|request| match request {
                Request::Recent(id) | Request::Growth(id) => self
                    .journal
                    .profile
                    .as_ref()
                    .is_some_and(|p| p.my_babies.iter().any(|b| b.id == *id)),
                _ => true,
            });
            #[cfg(all(target_os = "ios", not(test)))]
            super::shortcuts::bridge::membership_changed(self);
            #[cfg(target_os = "android")]
            {
                if old != self.journal.selected
                    && let Some(engine) = &self.engine
                {
                    crate::platform::clear_widget(&engine.inbox);
                }
                crate::platform::publish_controls(&self.control_update(&[]).to_string());
            }
        }
        if loading || old != self.journal.selected {
            self.reset_ranges();
            self.variants.clear();
            self.amounts.clear();
            self.cancel_station_note();
            if !family {
                self.root(Page::Family);
            } else if self.journal.prefs.station {
                self.root(Page::Station);
            } else if self.journal.selected.is_none() {
                if self
                    .journal
                    .profile
                    .as_ref()
                    .is_some_and(|p| !p.archived_babies.is_empty())
                {
                    self.root(Page::Settings);
                    self.open(Page::Setting(Setting::Family));
                } else {
                    self.root(Page::Family);
                    self.baby_form(None);
                }
            } else {
                self.root(Page::Home);
            }
            if let Some(code) = self.join.take()
                && !family
            {
                self.fields.set("join", code);
                self.open(Page::Join);
            } else if let Some(code) = self.approve.take() {
                self.fields.set("code", code);
                self.open(Page::Approve);
            }
        }
        if let Some(baby) = self.journal.selected
            && (loading || old != Some(baby))
        {
            self.begin_recent(baby);
        }
        #[cfg(any(test, target_os = "ios", target_os = "android"))]
        if changed || loading {
            self.refresh_timers();
        }
        if loading {
            self.resume_destination();
            // Importing from the previous web app needs the list of children.
            #[cfg(target_arch = "wasm32")]
            self.recover_entries();
        }
        if changed || loading {
            self.persist();
        }
        if let Some(link) = self.pending_link.take() {
            self.open_link(&link);
        }
    }

    fn newest_snapshot(&self, receipt: &crate::model::Event) -> crate::model::Event {
        let history = self
            .range
            .iter()
            .chain(&self.cached_ranges)
            .filter(|period| period.baby == receipt.baby_id)
            .flat_map(|period| &period.events);
        self.journal
            .recent
            .get(&receipt.baby_id)
            .into_iter()
            .flatten()
            .chain(history)
            .filter(|event| event.id == receipt.id && event.version > receipt.version)
            .max_by_key(|event| event.version)
            .unwrap_or(receipt)
            .clone()
    }

    // Return whether this reply changes the UI. Most periodic reads are unchanged.
    pub(super) fn respond(&mut self, request: Request, reply: Reply, tx: &mut Tx) -> bool {
        use Request as R;
        let reply = match reply {
            Reply::Written(Some(ref row)) | Reply::LocalPause(ref row)
                if self.journal.withdrawn(row.id) =>
            {
                Reply::Superseded
            }
            other => other,
        };
        match reply {
            Reply::AccountDeleted { cleanup_failed } => {
                self.signed_out();
                self.root(Page::AccountDeleted);
                if cleanup_failed {
                    self.warn("Your account was deleted. Clear this device’s app or site data to remove any remaining local copies.");
                }
            }
            Reply::SignedOut(web) => {
                if matches!(request, R::SignOut) {
                    self.signed_out();
                    self.persist();
                } else {
                    self.root(Page::Login);
                }
                self.web = web;
                if let Some(link) = self.pending_link.take() {
                    self.open_link(&link);
                }
            }
            Reply::SignedIn(owner, local) => {
                self.live = Default::default();
                #[cfg(any(test, target_os = "ios"))]
                {
                    self.home_seen = None;
                    self.home_profile_verified = false;
                }
                let paired = matches!(request, R::FinishPairing(_));
                self.advanced = false;
                self.delivery = None;
                self.push_status = "";
                #[cfg(any(test, target_os = "android", target_os = "ios"))]
                {
                    self.delivery_prompted = false;
                }
                self.web = owner.server.web.clone();
                self.owner = Some(owner);
                #[cfg(target_arch = "wasm32")]
                self.resume_browser_link(matches!(request, R::Verify(_) | R::VerifyCode { .. }));
                self.journal = local.journal;
                self.voice_off |= local.voice_off;
                self.wake_replay();
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.suspended = local.suspended;
                }
                self.journal.prefs.station |= paired;
                self.pairing = None;
                self.requests.clear();
                self.fields = Default::default();
                self.last_link = None;
                self.app_link_token = None;
                self.root(Page::Loading);
                if let Some(profile) = self.journal.profile.clone() {
                    self.show_profile(profile);
                } else {
                    self.persist();
                }
                self.refresh();
                #[cfg(any(test, target_os = "android", target_os = "ios"))]
                self.check_delivery();
            }
            #[cfg(any(test, target_os = "android", target_os = "ios"))]
            Reply::TimerDelivery(delivery) => {
                if let R::TimerDelivery(owner) = request
                    && self.owner.as_ref() == Some(owner.as_ref())
                {
                    self.delivery_revision = self.delivery_revision.wrapping_add(1);
                    if self.delivery.as_ref() != Some(&delivery) {
                        self.push_status = "";
                    }
                    self.delivery = Some(delivery);
                }
            }
            Reply::SignInEmail(mail) => {
                if matches!(request, R::Restore) {
                    self.web = mail.web.clone();
                    self.root(Page::Login);
                }
                self.email_sent(mail);
                if let Some(link) = self.pending_link.take() {
                    self.open_link(&link);
                }
            }
            Reply::ServerTrusted => {
                let retry = self.untrusted.take().and_then(|ask| ask.retry);
                self.declined_certificate = None;
                self.back();
                match retry {
                    Some(request) => self.submit(request),
                    None => self.refresh(),
                }
            }
            Reply::ServerSaved(web) => {
                if web != self.web {
                    self.last_link = None;
                    self.app_link_token = None;
                    self.fields.set("sign-in-code", "");
                    self.fields.set("password", "");
                    self.join = None;
                    self.approve = None;
                    self.destination = None;
                    self.fields.set("link", "");
                    self.fields.set("code", "");
                    self.fields.set("join", "");
                    #[cfg(any(target_os = "android", test))]
                    {
                        self.account_gone = true;
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.web = web;
                }
                #[cfg(target_arch = "wasm32")]
                {
                    self.preferred_server = (web != self.web).then_some(web);
                }
                self.advanced = false;
                self.fields.set("server", "");
                self.toast("Server saved", None);
            }
            Reply::Profile(profile) => {
                #[cfg(all(target_os = "android", feature = "android-voice"))]
                if matches!(request, R::Profile)
                    && self.owner.as_ref().is_some_and(|o| o.user == profile.me.id)
                {
                    super::shortcuts::bridge::profile_received();
                }
                #[cfg(any(test, target_os = "ios"))]
                {
                    self.home_profile_verified = self
                        .owner
                        .as_ref()
                        .is_some_and(|owner| owner.user == profile.me.id);
                    if self.home_profile_verified {
                        super::shortcuts::bridge::profile_received();
                    }
                }
                if self.page != Page::Loading
                    && self.pending_link.is_none()
                    && self.journal.profile.as_ref() == Some(&profile)
                {
                    return false;
                }
                self.show_profile(profile);
            }
            Reply::Baby(baby) => {
                let id = baby.id;
                let adding = matches!(request, R::SaveBaby { id: None, .. });
                if let Some(profile) = self.journal.profile.as_mut() {
                    if let Some(entry) = profile.my_babies.iter_mut().find(|b| b.id == id) {
                        *entry = baby;
                    } else {
                        profile.my_babies.push(baby);
                    }
                }
                if adding {
                    self.fields.setup = None;
                    self.choose_baby(id);
                    if let Some(email) = self.fields.optional("partner") {
                        self.fields.set("invite", &email);
                        self.submit(R::Invite(email));
                    }
                } else {
                    self.back();
                    self.persist();
                }
                self.enqueue(R::Profile);
                self.toast(
                    if adding {
                        "Baby added"
                    } else {
                        "Profile updated"
                    },
                    None,
                );
            }
            Reply::Device(link, web) => {
                self.web = web;
                if self.page == Page::Device {
                    self.transfer = None;
                    self.pairing = Some(link);
                    self.next_poll = self.now + TimeDelta::seconds(3);
                }
            }
            Reply::Pending => {}
            Reply::Approved(tokens) => {
                if let R::Poll(code) = request
                    && self.waiting_for_station(&code)
                {
                    self.pairing = None;
                    self.submit(R::FinishPairing(tokens));
                }
            }
            Reply::Redirected(web) => {
                if let R::Poll(code) = request {
                    if self.waiting_for_station(&code) {
                        self.pairing = None;
                        self.transfer = Some(Transfer::Leave { to: web, code });
                    }
                    return true;
                }
                self.redirect_deadline = None;
                if self.page != Page::Redirect {
                    return false;
                }
                if let Some(code) = self.code() {
                    let url = Self::pairing_url(&web, &code);
                    if tx.open_url_same_tab_redacted(url.as_str()).is_err() {
                        self.warn("Open your own Bubsie server and approve this code there.");
                    } else {
                        self.back();
                        self.toast("Finish pairing on your own server", None);
                    }
                }
            }
            Reply::Passkey(options) => {
                if let R::StartPasskey { register, .. } = request
                    && let Some(engine) = &self.engine
                {
                    self.credential = Some(register);
                    crate::platform::passkey(register, options, engine.inbox.clone());
                }
            }
            Reply::Passkeys(keys) => self.passkeys = Some(keys),
            Reply::Events(events) => match request {
                #[cfg(any(test, all(target_os = "android", feature = "android-voice")))]
                R::VoiceHistory { ticket, baby, .. } => {
                    super::shortcuts::bridge::history::received(ticket, baby, events);
                }
                R::Recent(id) => {
                    if self
                        .journal
                        .profile
                        .as_ref()
                        .is_some_and(|p| p.my_babies.iter().any(|b| b.id == id))
                    {
                        #[cfg(any(test, target_os = "ios", target_os = "android"))]
                        let confirmed = self.timer_gaps.remove(&id).is_some();
                        #[cfg(any(test, all(target_os = "android", feature = "android-voice")))]
                        super::shortcuts::bridge::recent_received(id);
                        #[cfg(any(test, target_os = "ios"))]
                        self.observe_home(id);
                        #[cfg(not(any(test, target_os = "ios", target_os = "android")))]
                        let confirmed = false;
                        if self.journal.recent.get(&id) != Some(&events) {
                            self.reconcile_ranges(id, &events);
                            self.journal.replace_recent(id, events);
                            self.persist();
                        } else if !confirmed && self.waiting_for_recent.is_none() {
                            return false;
                        }
                        self.finish_recent(id);
                    }
                }
                R::Range { baby, start, end }
                    if !self.requests.iter().any(|r| matches!(r, R::Range { .. }))
                        && Some(baby) == self.journal.selected =>
                {
                    self.range = Some(Period {
                        baby,
                        from: start,
                        to: end,
                        events,
                    });
                    self.reading = false;
                    self.read_failed = false;
                }
                _ => {}
            },
            Reply::Written(receipt) => self.record_write(request, receipt, false),
            Reply::LocalPause(row) => self.record_write(request, Some(row), true),
            Reply::Superseded => {
                if let R::Write(pending, _) = request {
                    if let Some(baby) = self.journal.acknowledge_superseded(pending.id) {
                        self.live = Default::default();
                        self.enqueue(R::Recent(baby));
                    }
                    self.persist();
                }
            }
            Reply::Growth(mut items) => {
                if let R::Growth(baby) = request
                    && self
                        .journal
                        .profile
                        .as_ref()
                        .is_some_and(|p| p.my_babies.iter().any(|b| b.id == baby))
                {
                    let recovered = self.growth_failed.remove(&baby);
                    items.retain(|m| m.baby_id == baby);
                    items.sort_by_key(|m| std::cmp::Reverse(m.measured_at));
                    if self.journal.growth.get(&baby) != Some(&items) {
                        self.journal.growth.insert(baby, items);
                        self.persist();
                    } else {
                        return recovered;
                    }
                }
            }
            Reply::Measurement(item) => {
                let items = self.journal.growth.entry(item.baby_id).or_default();
                items.retain(|m| m.id != item.id);
                items.push(item);
                items.sort_by_key(|m| std::cmp::Reverse(m.measured_at));
                self.point = None;
                self.persist();
                self.back();
                self.feedback(tx);
                self.toast("Measurement saved", None);
            }
            Reply::Ok => self.completed(request),
        }
        true
    }

    fn record_write(
        &mut self,
        request: Request,
        receipt: Option<crate::model::Event>,
        local_pause: bool,
    ) {
        // Resolve once before projecting into separate periods. A moved
        // event may only have its newer revision in a different range.
        let saved = receipt.as_ref().map(|row| self.newest_snapshot(row));
        if let Request::Write(pending, _) = request
            && let Some((id, baby)) = self.journal.acknowledge(pending.id, saved.clone())
        {
            if local_pause
                && let Some(row) = &saved
                && let Change::Edit { before, after } = &pending.change
                && before.running()
                && after.paused
                && !row.active_timer()
                && row.version.is_some()
                && row.version == pending.base.and_then(|v| v.checked_add(1))
                && row.started_at.timestamp_millis() == after.started_at.timestamp_millis()
                && row.ended_at.map(|t| t.timestamp_millis())
                    == after.ended_at.map(|t| t.timestamp_millis())
                && !self.journal.outbox.iter().any(|p| {
                    p.change.event().id == id
                        && (matches!(p.change, Change::Delete(_)) || !p.change.event().paused)
                })
            {
                self.journal.paused.insert(id);
            }
            self.live.written(baby, id, saved.clone());
            // Only advance a draft when its exact optimistic contents
            // were confirmed. A refresh from a different writer cannot
            // change the revision the caregiver reviewed.
            if let (Some(original), Some(receipt)) = (&mut self.entry.original, &receipt)
                && original == pending.change.event()
            {
                original.version = receipt.version;
            }
            for period in self
                .range
                .iter_mut()
                .chain(&mut self.cached_ranges)
                .filter(|p| p.baby == baby)
            {
                let item = saved
                    .as_ref()
                    .filter(|e| e.overlaps(period.from, period.to, self.now))
                    .cloned();
                update_snapshot(&mut period.events, id, item);
            }
            self.persist();
        }
    }

    fn waiting_for_station(&self, code: &str) -> bool {
        self.page == Page::Device
            && self.owner.is_none()
            && self.pairing.as_ref().is_some_and(|p| p.code == code)
    }

    // Every running timer is authoritative, but only the recent page covers
    // completed entries. Keep older history between visits.
    fn reconcile_ranges(&mut self, baby: Id, recent: &[crate::model::Event]) {
        let floor = crate::journal::recent_floor(recent);
        let ids: std::collections::HashSet<_> = recent.iter().map(|e| e.id).collect();
        for period in self
            .range
            .iter_mut()
            .chain(&mut self.cached_ranges)
            .filter(|p| p.baby == baby)
        {
            period.events.retain(|e| {
                !e.active_timer()
                    && !ids.contains(&e.id)
                    && floor.is_some_and(|start| e.started_at <= start)
            });
            period.events.extend(
                recent
                    .iter()
                    .filter(|e| e.overlaps(period.from, period.to, self.now))
                    .cloned(),
            );
        }
    }

    fn completed(&mut self, request: Request) {
        use Request::*;
        match request {
            #[cfg(any(test, target_os = "android", target_os = "ios"))]
            TimerPush(_, body) => {
                if body["topic"].is_string() && self.push_status == "connecting" {
                    self.push_status = "ready";
                }
            }
            SendDeletionCode => {
                self.fields.set("deletion", "");
                self.deletion_resend_at = Some(self.now + TimeDelta::minutes(1));
                if self.page == Page::DeletionCode {
                    self.toast("Check your email for a new code", None);
                } else {
                    self.open(Page::DeletionCode);
                }
            }
            Archive(id, _, confirmed) => {
                self.fields.set("archive-name", "");
                self.root(Page::Loading);
                if confirmed.is_some()
                    && let Some(mut profile) = self.journal.profile.clone()
                    && let Some(index) = profile.my_babies.iter().position(|b| b.id == id)
                {
                    profile
                        .archived_babies
                        .push(profile.my_babies.remove(index));
                    self.show_profile(profile);
                }
                self.enqueue(Profile);
            }
            CreateHousehold | Join(_) => {
                self.join = None;
                self.root(Page::Loading);
                self.enqueue(Profile);
            }
            Invite(_) => {
                self.fields.set("invite", "");
                self.toast("Invitation sent", None);
            }
            Approve(_) => {
                self.approve = None;
                self.fields.set("code", "");
                if !self.back() {
                    self.root(Page::Loading);
                    self.enqueue(Profile);
                }
                self.toast("Device paired", None);
            }
            Redirect { .. } => {
                self.redirect_deadline = Some(self.now + TimeDelta::seconds(90));
                self.next_poll = self.now;
            }
            DeleteMeasurement(id) => {
                if let Some(baby) = self.journal.selected
                    && let Some(items) = self.journal.growth.get_mut(&baby)
                {
                    items.retain(|m| m.id != id);
                    self.point = None;
                    self.persist();
                }
                self.back();
                self.toast("Measurement removed", None);
            }
            Revoke(_) | FinishPasskey { register: true, .. } => {
                if matches!(request, Revoke(_)) {
                    self.back();
                }
                self.fields.set("nickname", "");
                self.enqueue(Passkeys);
                self.toast("Passkeys updated", None);
            }
            _ => {}
        }
    }

    fn failed(&mut self, request: Request, error: Error) {
        let ask = match &error {
            Error::Untrusted(server) => Some((
                server.clone(),
                request.foreground().then(|| request.clone()),
            )),
            _ => None,
        };
        self.handle_failure(request, error);
        if let Some((server, retry)) = ask {
            self.ask_to_trust(server, retry);
        }
    }

    // Background requests ask once per certificate. Anything the caregiver
    // starts asks again, because it can't finish without an answer.
    fn ask_to_trust(&mut self, server: crate::api::Untrusted, retry: Option<Request>) {
        if matches!(self.page, Page::Loading | Page::Confirm(_))
            || (retry.is_none() && self.declined_certificate.as_ref() == Some(&server.fingerprint))
        {
            return;
        }
        self.open(Page::Confirm(super::Confirm::Certificate));
        self.untrusted = Some(super::AskTrust { server, retry });
    }

    fn handle_failure(&mut self, request: Request, error: Error) {
        #[cfg(any(
            test,
            target_os = "ios",
            all(target_os = "android", feature = "android-voice")
        ))]
        super::shortcuts::bridge::read_failed(&request, &error);
        #[cfg(any(test, target_os = "ios"))]
        if matches!(request, Request::Profile) && !error.is_outage() {
            self.home_seen = None;
            self.home_profile_verified = false;
        }
        if let Request::Poll(code) = &request
            && !self.waiting_for_station(code)
        {
            return;
        }
        #[cfg(any(test, target_os = "android", target_os = "ios"))]
        if matches!(request, Request::TimerPush(..) | Request::TimerDelivery(_))
            && error != Error::Expired
        {
            self.push_status = "failed";
            return;
        }
        if error == Error::Expired {
            self.expired();
            return;
        }
        #[cfg(any(test, all(target_os = "android", feature = "android-voice")))]
        if matches!(request, Request::VoiceHistory { .. }) {
            return;
        }
        self.offline = matches!(
            error,
            Error::Unavailable | Error::Insecure | Error::Untrusted(_)
        );
        self.server_outdated = error == Error::ServerOutdated;
        if let Request::Write(op, _) = request {
            if error.is_outage() || error == Error::Unauthorized {
                if let Some(p) = self.journal.outbox.iter_mut().find(|p| p.id == op.id) {
                    let delay = p.backoff_ms(Id::new_v4().as_u128() as u32);
                    p.due = self.now + TimeDelta::milliseconds(delay);
                    self.persist();
                }
            } else {
                self.journal.reject(op.id, error.message());
                if error.message().starts_with("SYNC_REMOVED") {
                    self.enqueue(Request::Profile);
                } else if error.message().starts_with("SYNC_CONFLICT")
                    && self.journal.active_child(&op.change)
                {
                    self.enqueue(Request::Recent(op.change.event().baby_id));
                }
                self.persist();
                if self.journal.outbox.iter().any(|p| p.id == op.id) {
                    self.warn(if matches!(op.change, Change::Delete(_)) {
                        "Couldn’t delete this entry. It’s back in the log."
                    } else {
                        "An entry needs your attention."
                    });
                }
            }
            return;
        }
        if let Request::Recent(id) = &request {
            #[cfg(any(test, target_os = "ios", target_os = "android"))]
            {
                if matches!(error, Error::Unauthorized | Error::Refused(_)) {
                    self.timer_gaps.insert(*id, TimerGap::Denied);
                } else {
                    self.timer_gaps.entry(*id).or_insert(TimerGap::Unconfirmed);
                }
            }
            self.finish_recent(*id);
        }
        match request {
            #[cfg(target_arch = "wasm32")]
            Request::RegisterStation { .. } => self.transfer = None,
            #[cfg(not(target_arch = "wasm32"))]
            Request::MoveStation { .. } => self.transfer = None,
            Request::VerifyCode { .. } if !error.is_outage() => {
                self.fields.set("sign-in-code", "");
            }
            Request::Verify(_) if self.page == Page::AppLink && !error.is_outage() => {
                self.app_link_token = None;
                self.root(Page::Login);
            }
            Request::DeleteAccount(_) => {
                self.back();
                self.fields.set("deletion", "");
                if self.offline {
                    self.warn("Couldn’t confirm deletion. Reconnect and check your account before trying again.");
                    return;
                }
            }
            Request::Range { .. } => {
                if self
                    .requests
                    .iter()
                    .any(|r| matches!(r, Request::Range { .. }))
                {
                    return;
                }
                self.read_failed = true;
                self.reading = false;
            }
            Request::Poll(_) | Request::CheckRedirect(_) if !self.offline => {
                self.pairing = None;
                self.redirect_deadline = None;
            }
            Request::Growth(id) => {
                self.growth_failed.insert(id);
                return;
            }
            Request::Recent(_) | Request::Profile
                if self.page != Page::Loading && (self.offline || self.server_outdated) =>
            {
                return;
            }
            _ => {}
        }
        self.warn(error.message());
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
