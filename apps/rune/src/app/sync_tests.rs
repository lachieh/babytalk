use chrono::Days;

#[path = "reminder_tests.rs"]
mod reminder_tests;

use super::*;
use crate::{
    app::{Confirm, History},
    model::Kind,
    scenes,
    storage::{Owner, Server, SignInEmail},
};

fn signed_in() -> State {
    let mut s = State::default();
    scenes::today(&mut s);
    s.owner = Some(Owner {
        server: Server {
            web: s.web.clone(),
            api: s.web.join("/graphql").unwrap(),
        },
        user: s.journal.profile.as_ref().unwrap().me.id,
    });
    s
}

#[test]
fn idle_reads_keep_the_current_frame_but_refreshes_that_enable_actions_repaint() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    let profile = s.journal.profile.clone().unwrap();
    let recent = s.events();
    let growth = s.measurements().to_vec();
    let mut tx = Tx::default();
    assert!(!s.respond(Request::Profile, Reply::Profile(profile), &mut tx));
    assert!(!s.respond(
        Request::Recent(baby),
        Reply::Events(recent.clone()),
        &mut tx
    ));
    assert!(!s.respond(
        Request::Growth(baby),
        Reply::Growth(growth.clone()),
        &mut tx
    ));
    s.begin_recent(baby);
    assert!(!s.ready());
    assert!(s.respond(Request::Recent(baby), Reply::Events(recent), &mut tx));
    assert!(s.ready());
    s.growth_failed.insert(baby);
    assert!(s.respond(Request::Growth(baby), Reply::Growth(growth), &mut tx));
    assert!(s.growth_failed.is_empty());
}

#[test]
fn an_unsynced_timer_keeps_ticking_on_the_log_but_not_on_static_pages() {
    let mut s = signed_in();
    s.quick(Kind::Sleep);
    assert_eq!(s.visible_clock(s.now), Some(1));
    let nap = s
        .events()
        .into_iter()
        .find(|event| event.running())
        .unwrap();
    s.edit(nap.id);
    assert_eq!(s.visible_clock(s.now), Some(1));
    s.back();
    s.open(Page::Settings);
    assert_eq!(s.visible_clock(s.now), None);
    s.back();
    assert_eq!(s.visible_clock(s.now), Some(1));
}

fn reply(s: &mut State, request: Request, result: Reply) {
    s.respond(request, result, &mut Tx::default());
}

#[test]
fn a_server_change_waits_for_a_successful_save_and_drops_old_sign_in_links() {
    let mut s = State {
        page: Page::Login,
        ..State::default()
    };
    let initial = s.web.clone();
    s.fields.set("email", "caregiver@example.test");
    s.fields.set("link", "private-link");
    s.last_link = Some(SignInEmail {
        web: initial.clone(),
        email: "caregiver@example.test".into(),
        request_id: Some(Id::new_v4()),
        sent_at: s.now - TimeDelta::seconds(15),
    });
    s.fields.set("sign-in-code", "012345");
    s.toggle_advanced();
    for invalid in [
        "",
        "family.local",
        "file:///secret",
        "http:bad",
        "https:family.local/path://example.test",
        "https:///two",
        "http://host:0",
        "https://name:password@host",
        "https://host/?token=private",
        "https://host/#station=private",
    ] {
        s.fields.set("server", invalid);
        s.connect();
        assert!(
            s.error.is_some() && s.requests.is_empty(),
            "Accepted {invalid}"
        );
    }
    s.fields
        .set("server", "  https://Family.Local:3456/dashboard  ");
    s.send_link();
    assert!(s.requests.is_empty());
    s.connect();
    let request = s.requests.pop_front().unwrap();
    let web = url::Url::parse("https://family.local:3456").unwrap();
    assert!(matches!(&request, Request::SaveServer(url) if *url == web));
    s.failed(request, Error::Invalid("Storage unavailable"));
    assert_eq!(s.web, initial);
    assert!(s.advanced);
    assert_eq!(s.fields.get("link"), "private-link");
    s.connect();
    let request = s.requests.pop_front().unwrap();
    reply(&mut s, request, Reply::ServerSaved(web.clone()));
    assert_eq!(s.web, web);
    assert!(!s.advanced);
    assert_eq!(s.fields.get("email"), "caregiver@example.test");
    assert!(s.fields.get("link").is_empty());
    assert!(s.resend_delay().is_none());
    assert!(s.sign_in_request().is_none());
    assert!(s.fields.get("sign-in-code").is_empty());
    s.toggle_advanced();
    assert_eq!(s.fields.get("server"), "https://family.local:3456");
    s.back();
    assert!(!s.advanced);
    assert_eq!(s.web, web);
}

fn awaiting_deletion_code() -> State {
    let mut s = signed_in();
    s.open(Page::DeleteAccount);
    s.request_deletion();
    let send = s.requests.pop_front().unwrap();
    assert!(matches!(send, Request::SendDeletionCode));
    reply(&mut s, send, Reply::Ok);
    assert_eq!(s.page, Page::DeletionCode);
    s
}

#[test]
fn deletion_can_be_cancelled_and_cannot_be_submitted_without_review() {
    let mut s = awaiting_deletion_code();
    assert_eq!(s.deletion_delay(), 60);
    s.request_deletion();
    s.fields.set("deletion", "1234567x");
    s.review_deletion();
    assert_eq!(s.page, Page::DeletionCode);
    assert!(s.error.is_some());
    s.fields.set("deletion", "01234567");
    s.confirm(Confirm::Account);
    assert!(s.requests.is_empty());
    s.review_deletion();
    assert_eq!(s.page, Page::Confirm(Confirm::Account));
    s.back();
    assert_eq!(s.page, Page::DeletionCode);
    assert!(s.owner.is_some());
    s.back();
    assert!(s.fields.get("deletion").is_empty());
    s.request_deletion();
    assert_eq!(s.page, Page::DeletionCode);
    assert!(s.requests.is_empty());
    s.now += TimeDelta::seconds(60);
    s.request_deletion();
    assert!(matches!(
        s.requests.pop_front(),
        Some(Request::SendDeletionCode)
    ));
}

#[test]
fn unsuccessful_deletion_requires_a_new_confirmation_and_keeps_local_work() {
    for error in [Error::Refused("Expired code".into()), Error::Unavailable] {
        let mut s = awaiting_deletion_code();
        s.fields.set("deletion", "12345678");
        s.review_deletion();
        s.confirm(Confirm::Account);
        let request = s.requests.pop_front().unwrap();
        s.failed(request, error);
        assert_eq!(s.page, Page::DeletionCode);
        assert!(s.fields.get("deletion").is_empty());
        assert!(s.error.is_some());
        assert!(s.owner.is_some());
        assert!(s.journal.profile.is_some());
        assert!(s.requests.is_empty());
    }
}

#[test]
fn committed_deletion_resets_the_app_even_when_local_cleanup_needs_help() {
    for cleanup_failed in [false, true] {
        let mut s = awaiting_deletion_code();
        s.fields.set("deletion", "01234567");
        s.review_deletion();
        s.confirm(Confirm::Account);
        s.confirm(Confirm::Account);
        assert_eq!(s.requests.len(), 1);
        let request = s.requests.pop_front().unwrap();
        assert!(matches!(&request, Request::DeleteAccount(code) if code == "01234567"));
        s.enqueue(Request::Profile);
        reply(&mut s, request, Reply::AccountDeleted { cleanup_failed });
        assert_eq!(s.page, Page::AccountDeleted);
        assert_eq!(s.error.is_some(), cleanup_failed);
        assert!(s.owner.is_none());
        assert!(s.journal.profile.is_none());
        assert!(s.journal.recent.is_empty());
        assert!(s.journal.growth.is_empty());
        assert!(s.fields.get("deletion").is_empty());
        assert!(s.requests.is_empty());
        assert!(!s.back());
    }
}

fn station() -> State {
    let mut s = State {
        page: Page::Login,
        ..State::default()
    };
    s.open(Page::Device);
    let request = s.requests.pop_front().unwrap();
    let link = crate::api::DeviceCode {
        code: "ABCDEFGH".into(),
        expires_at: s.now + TimeDelta::minutes(15),
    };
    let web = s.web.clone();
    reply(&mut s, request, Reply::Device(link, web));
    s
}

#[test]
fn station_contacts_a_different_server_only_after_confirmation() {
    let mut s = station();
    let web = url::Url::parse("https://family.example.test").unwrap();
    reply(
        &mut s,
        Request::Poll("ABCDEFGH".into()),
        Reply::Redirected(web.clone()),
    );
    assert!(s.requests.is_empty());
    assert!(s.pairing.is_none());
    assert_ne!(s.web, web);
    s.transfer
        .clone()
        .unwrap()
        .accept(&mut s, &mut Tx::default());
    assert!(
        matches!(s.requests.pop_front(), Some(Request::MoveStation { code, to }) if code == "ABCDEFGH" && to == web)
    );
}

#[test]
fn closing_pairing_ignores_late_approval_and_discards_old_polls() {
    let mut s = station();
    let tokens = crate::storage::Tokens {
        token: "test".into(),
        refresh_token: "test".into(),
        user: signed_in().journal.profile.unwrap().me,
    };
    s.enqueue(Request::Poll("ABCDEFGH".into()));
    s.back();
    assert_eq!(s.page, Page::Login);
    reply(
        &mut s,
        Request::Poll("ABCDEFGH".into()),
        Reply::Approved(tokens.clone()),
    );
    assert!(s.requests.is_empty());
    assert!(s.owner.is_none());
    let mut s = station();
    reply(
        &mut s,
        Request::Poll("ZZZZZZZZ".into()),
        Reply::Approved(tokens.clone()),
    );
    assert!(s.requests.is_empty());
    s.failed(Request::Poll("ZZZZZZZZ".into()), Error::Unavailable);
    assert!(!s.offline);
    reply(
        &mut s,
        Request::Poll("ABCDEFGH".into()),
        Reply::Approved(tokens),
    );
    assert!(matches!(
        s.requests.pop_front(),
        Some(Request::FinishPairing(_))
    ));
}

#[test]
fn changing_address_does_not_inherit_the_previous_resend_timer() {
    let mut s = State {
        page: Page::Login,
        ..State::default()
    };
    s.fields.set("email", "First@example.test");
    assert_eq!(s.resend_delay(), None);
    s.send_link();
    let sent = s.requests.pop_front().unwrap();
    let mail = SignInEmail {
        web: s.web.clone(),
        email: "first@example.test".into(),
        request_id: Some(Id::new_v4()),
        sent_at: s.now,
    };
    reply(&mut s, sent, Reply::SignInEmail(mail));
    assert_eq!(s.page, Page::Mail);
    assert_eq!(s.resend_delay(), Some(30));
    s.now += TimeDelta::milliseconds(29_500);
    assert_eq!(s.resend_delay(), Some(1));
    s.back();
    s.send_link();
    assert!(s.requests.is_empty());
    assert_eq!(s.page, Page::Mail);
    s.back();
    s.fields.set("email", "Second@example.test");
    assert_eq!(s.resend_delay(), None);
    s.send_link();
    assert!(
        matches!(s.requests.pop_front(), Some(Request::SendLink(email)) if email == "second@example.test")
    );
}

#[test]
fn a_home_certificate_asks_first_and_then_finishes_what_was_started() {
    let mut s = State {
        page: Page::Login,
        ..Default::default()
    };
    let server = crate::app::AskTrust::sample().server;
    let asking = Page::Confirm(super::super::Confirm::Certificate);
    s.fields.set("email", "parent@example.test");
    s.send_link();
    let request = s.requests.pop_front().unwrap();
    s.failed(request, Error::Untrusted(server.clone()));
    assert_eq!(s.page, asking);
    assert!(s.requests.is_empty(), "nothing continues without an answer");

    s.confirm(super::super::Confirm::Certificate);
    let trust = s.requests.pop_front().unwrap();
    assert!(matches!(&trust, Request::TrustServer(found) if *found == server));
    reply(&mut s, trust, Reply::ServerTrusted);
    assert_eq!(s.page, Page::Login);
    assert!(matches!(s.requests.pop_front(), Some(Request::SendLink(_))));
}

#[test]
fn declining_a_certificate_stops_background_requests_from_asking_again() {
    let mut s = signed_in();
    let server = crate::app::AskTrust::sample().server;
    let asking = Page::Confirm(super::super::Confirm::Certificate);
    let page = s.page;
    s.failed(Request::Profile, Error::Untrusted(server.clone()));
    assert_eq!(s.page, asking);
    assert!(s.offline, "entries wait on the device");
    assert!(s.back());
    s.failed(Request::Profile, Error::Untrusted(server.clone()));
    assert_eq!(s.page, page);
    let other = crate::api::Untrusted {
        fingerprint: "another".into(),
        changed: true,
        ..server
    };
    s.failed(Request::Profile, Error::Untrusted(other));
    assert_eq!(s.page, asking);
}

#[test]
fn phones_only_save_https_servers_or_one_on_the_phone_itself() {
    for (address, saved) in [
        ("https://family.example.com", true),
        ("https://192.168.1.5:3000", true),
        ("http://localhost:3000", true),
        ("http://127.0.0.1:3000", true),
        ("http://192.168.1.5:3000", false),
        ("http://bubsie.local", false),
        ("http://localhost.example.com", false),
    ] {
        let mut s = State {
            page: Page::Login,
            ..Default::default()
        };
        s.toggle_advanced();
        s.fields.set("server", address);
        s.connect();
        assert_eq!(!s.requests.is_empty(), saved, "{address}");
        assert_eq!(s.error.is_none(), saved, "{address}");
    }
}

#[test]
fn only_the_review_server_takes_a_demo_password() {
    for (web, demo) in [
        ("https://review.bubsie.app/", true),
        ("https://bubsie.app/", false),
        ("http://review.bubsie.app/", false),
        ("https://review.bubsie.app:8443/", false),
        ("https://review.bubsie.app.example.test/", false),
    ] {
        let mut s = State {
            web: url::Url::parse(web).unwrap(),
            ..Default::default()
        };
        s.fields.set("email", "Play@review.bubsie.app");
        s.send_link();
        if demo {
            assert!(s.error.is_some() && s.requests.is_empty());
            s.fields.set("password", "long-demo-password");
            s.send_link();
        }
        let request = s.requests.pop_front().unwrap();
        assert_eq!(
            matches!(&request, Request::Demo { email, password }
            if email == "play@review.bubsie.app" && password == "long-demo-password"),
            demo,
            "{web}"
        );
        assert_eq!(matches!(request, Request::SendLink(_)), !demo, "{web}");
    }
}

#[test]
fn reopening_an_email_keeps_the_resend_delay_and_accepts_a_leading_zero() {
    let mut s = State::default();
    let id = Id::new_v4();
    let mail = SignInEmail {
        web: url::Url::parse("https://family.example/").unwrap(),
        email: "parent@example.test".into(),
        request_id: Some(id),
        sent_at: s.now - TimeDelta::seconds(20),
    };
    reply(&mut s, Request::Restore, Reply::SignInEmail(mail.clone()));
    assert_eq!(s.page, Page::Mail);
    assert_eq!(s.web, mail.web);
    assert_eq!(s.fields.get("email"), mail.email);
    assert_eq!(s.resend_delay(), Some(10));
    for invalid in ["", "12345", "1234567", "abc123", "１２３４５６"] {
        s.fields.set("sign-in-code", invalid);
        s.verify_code();
        assert!(s.error.is_some() && s.requests.is_empty());
    }
    s.fields.set("sign-in-code", "012 345");
    s.verify_code();
    let req = s.requests.pop_front().unwrap();
    assert!(
        matches!(&req, Request::VerifyCode { request_id, code } if *request_id == id && code == "012345")
    );
    s.failed(req, Error::Invalid("Try again."));
    assert!(s.fields.get("sign-in-code").is_empty());
    assert_eq!(s.sign_in_request(), Some(id));
    assert!(s.back());
    assert_eq!(s.page, Page::Login);
}

#[test]
fn a_link_tapped_while_sending_or_restoring_an_email_is_not_lost() {
    for restoring in [true, false] {
        let mut s = State::default();
        let mail = SignInEmail {
            web: url::Url::parse("https://family.example/").unwrap(),
            email: "parent@example.test".into(),
            request_id: Some(Id::new_v4()),
            sent_at: s.now,
        };
        let token = Id::new_v4();
        let url = mail
            .web
            .join(&format!("/auth/verify#token={token}"))
            .unwrap();
        if restoring {
            s.current = Some(Request::Restore);
        } else {
            s.page = Page::Login;
            s.web = mail.web.clone();
            s.current = Some(Request::SendLink(mail.email.clone()));
        }
        s.open_link(url.as_str());
        let req = s.current.take().unwrap();
        reply(&mut s, req, Reply::SignInEmail(mail));
        assert!(
            matches!(s.requests.pop_front(), Some(Request::Verify(t)) if t == token.to_string())
        );
        assert!(s.requests.is_empty());
        assert!(s.pending_link.is_none());
    }
}

#[test]
fn links_and_manual_entry_accept_formatted_codes_and_reject_incomplete_ones() {
    let mut s = State {
        page: Page::Login,
        ..State::default()
    };
    for path in [
        "/dashboard/join?code=",
        "/dashboard/join?code=zzzzzzzz",
        "/auth/approve?code=01234567",
        "/auth/approve",
    ] {
        s.error = None;
        s.open_link(s.web.join(path).unwrap().as_str());
        assert_eq!(s.page, Page::Login);
        assert!(s.error.is_some(), "{path}");
        assert!(s.approve.is_none() && s.join.is_none() && s.requests.is_empty());
    }
    s.open_link(
        s.web
            .join("/dashboard/join/?code=AB12-34cd")
            .unwrap()
            .as_str(),
    );
    assert_eq!(s.join.as_deref(), Some("ab1234cd"));
    s.open_link(
        s.web
            .join("/auth/approve?code=abcd%20efgh")
            .unwrap()
            .as_str(),
    );
    assert_eq!(s.page, Page::Approve);
    assert_eq!(s.code().as_deref(), Some("ABCDEFGH"));
    s.fields.set("join", "00Ff-2 3d5");
    s.join();
    assert!(matches!(s.requests.pop_front(), Some(Request::Join(code)) if code == "00ff23d5"));
}

#[test]
fn cross_server_links_cannot_select_a_destination_or_submit_credentials() {
    let mut s = State {
        page: Page::Login,
        ..State::default()
    };
    let token = Id::new_v4();
    s.open_link(&format!(
        "https://elsewhere.example/auth/verify?token={token}"
    ));
    assert!(s.error.is_some());
    assert!(s.requests.is_empty());
    s.open_link(
        s.web
            .join(&format!("/auth/verify?token={token}&join=abc12345"))
            .unwrap()
            .as_str(),
    );
    assert!(matches!(s.requests.pop_front(),Some(Request::Verify(t)) if t==token.to_string()));
    assert_eq!(s.join.as_deref(), Some("abc12345"));
}

#[test]
fn a_signed_in_browser_keeps_its_session_and_directs_native_mail_back_to_the_app() {
    let mut s = signed_in();
    s.os = crate::platform::Os::Browser;
    let original = s.page;
    let user = s.owner.as_ref().unwrap().user;
    let url = s
        .web
        .join(&format!("/auth/verify#token={}", Id::new_v4()))
        .unwrap();
    s.open_link(url.as_str());
    assert_eq!(s.page, Page::AppLink);
    assert!(s.app_link_token.is_none());
    s.continue_in_browser();
    assert!(s.requests.is_empty());
    s.back();
    assert_eq!(s.page, original);
    assert_eq!(s.owner.unwrap().user, user);
}

#[test]
fn native_sign_in_links_reach_the_selected_server_on_a_cold_or_warm_launch() {
    let web = url::Url::parse("https://family.example:3443/").unwrap();
    for page in [Page::Loading, Page::Mail] {
        let mut s = State {
            page,
            ..State::default()
        };
        let token = Id::new_v4();
        let link = web.join(&format!("/auth/verify#token={token}")).unwrap();
        if page == Page::Mail {
            s.web = web.clone();
        }
        s.open_link(link.as_str());
        if page == Page::Loading {
            assert!(s.requests.is_empty());
            reply(&mut s, Request::Restore, Reply::SignedOut(web.clone()));
        }
        assert!(
            matches!(s.requests.pop_front(), Some(Request::Verify(t)) if t == token.to_string())
        );
        assert!(s.requests.is_empty());
    }
}

#[test]
fn signed_out_invitation_and_approval_survive_verification() {
    for (path, target, key) in [
        ("/dashboard/join?code=abc12345", Page::Join, "join"),
        ("/auth/approve?code=ABCDEFGH", Page::Approve, "code"),
    ] {
        let mut signed = signed_in();
        let mut profile = signed.journal.profile.take().unwrap();
        profile.my_household = None;
        profile.my_babies.clear();
        let mut s = State {
            page: Page::Login,
            ..State::default()
        };
        let url = s.web.join(path).unwrap();
        s.open_link(url.as_str());
        if target == Page::Approve {
            s.approve_code();
        }
        reply(
            &mut s,
            Request::Verify(String::new()),
            Reply::SignedIn(signed.owner.unwrap(), Box::default()),
        );
        reply(&mut s, Request::Profile, Reply::Profile(profile));
        assert_eq!(s.page, target);
        assert_eq!(s.fields.get(key), url.query_pairs().next().unwrap().1);
    }
}

#[test]
fn shared_codes_work_with_the_original_web_routes_and_native_receivers() {
    let mut s = State {
        web: url::Url::parse("https://family.example.test:8443").unwrap(),
        page: Page::Login,
        ..State::default()
    };
    let invite = s.invitation_url("abc12345");
    assert_eq!(
        invite.as_str(),
        "https://family.example.test:8443/dashboard/join?code=abc12345"
    );
    s.open_link(invite.as_str());
    assert_eq!(s.join.as_deref(), Some("abc12345"));

    let pairing = State::pairing_url(&s.web, "ABCDEFGH");
    assert_eq!(
        pairing.as_str(),
        "https://family.example.test:8443/auth/approve?code=ABCDEFGH"
    );
    s.open_link(pairing.as_str());
    assert_eq!(s.page, Page::Approve);
    assert_eq!(s.fields.get("code"), "ABCDEFGH");
}

#[test]
fn web_history_and_dashboard_links_open_the_corresponding_native_views() {
    let mut s = signed_in();
    for (path, page, history) in [
        ("/history/days", Page::History, Some(History::Days)),
        (
            "/history/week?week=2026-09-08",
            Page::History,
            Some(History::Week),
        ),
        ("/history/averages", Page::History, Some(History::Averages)),
        ("/dashboard/pump", Page::Pump, None),
        ("/dashboard/growth", Page::Growth, None),
        ("/dashboard", Page::Home, None),
        ("/history", Page::History, Some(History::List)),
        (
            "/history/list?date=2026-09-10",
            Page::History,
            Some(History::List),
        ),
    ] {
        s.open_link(s.web.join(path).unwrap().as_str());
        assert_eq!(s.page, page, "{path}");
        if let Some(history) = history {
            assert_eq!(s.history, history);
        }
    }
    assert_eq!(s.day, Some("2026-09-10".parse().unwrap()));
    assert_eq!(s.week, "2026-09-06".parse::<crate::model::Day>().unwrap());
}

#[test]
fn deep_link_before_launch_waits_for_profile_and_round_trips_the_selected_week() {
    let mut signed = signed_in();
    let mut s = State {
        now: signed.now,
        ..State::default()
    };
    let week = s.web.join("/history/week?week=2026-09-08").unwrap();
    s.open_link(week.as_str());
    reply(
        &mut s,
        Request::Restore,
        Reply::SignedIn(signed.owner.unwrap(), Box::default()),
    );
    reply(
        &mut s,
        Request::Profile,
        Reply::Profile(signed.journal.profile.take().unwrap()),
    );
    assert_eq!((s.page, s.history), (Page::History, History::Week));
    assert!(s.week_url().ends_with("/history/week?week=2026-09-06"));
    assert!(s.requests.iter().any(|r|matches!(r,Request::Range {start,end,..} if *start==crate::model::midnight(s.week) && *end==crate::model::midnight(s.week+Days::new(7)))));
}

#[test]
fn quick_log_waits_for_the_correct_baby_and_recovers_offline() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    s.begin_recent(baby);
    assert!(!s.ready());
    s.finish_recent(Id::new_v4());
    s.quick(Kind::Sleep);
    assert!(s.journal.outbox.is_empty());
    s.failed(Request::Recent(baby), Error::Unavailable);
    assert!(s.offline && s.ready());
    s.quick(Kind::Sleep);
    s.quick(Kind::Sleep);
    assert_eq!(s.journal.outbox.len(), 1);
    s.failed(Request::Profile, Error::Expired);
    assert_eq!(s.page, Page::Login);
    assert!(s.events().is_empty() && s.owner.is_none() && s.journal.profile.is_none());
}

#[test]
fn an_older_server_holds_new_logs_until_it_is_updated() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    s.quick(Kind::Diaper);
    let op = s.journal.outbox[0].clone();
    let diaper = op.change.event().clone();
    for request in [
        Request::Write(Box::new(op.clone()), s.now),
        Request::Recent(baby),
        Request::Profile,
    ] {
        s.failed(request, Error::ServerOutdated);
    }
    assert!(s.server_outdated && s.ready());
    assert_eq!(s.error, None);
    assert!(s.replay_pending());
    assert!(s.events().contains(&diaper));
    let held = &s.journal.outbox[0];
    assert!(held.id == op.id && held.error.is_none() && held.due > s.now);

    s.retry(None);
    let sent = s.journal.ready(s.now).unwrap().clone();
    assert_eq!(sent.id, op.id);
    let saved = crate::model::Event {
        version: Some(1),
        ..diaper
    };
    let request = Request::Write(Box::new(sent), s.now);
    reply(&mut s, request, Reply::Written(Some(saved)));
    assert!(s.journal.outbox.is_empty());
}

#[test]
fn voice_stays_off_through_sign_out_account_changes_and_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::isolated(dir.path().to_owned());
    let mut s = signed_in();
    s.engine = Some(Engine::new(vault.clone(), std::sync::Arc::new(|| {})));
    s.toggle_voice(&mut Tx::default());
    s.preferences(|prefs| prefs.night_mode = true);
    let web = s.web.clone();
    let owner = s.owner.clone().unwrap();
    reply(&mut s, Request::SignOut, Reply::SignedOut(web.clone()));
    assert!(s.voice_off && !s.journal.prefs.night_mode);

    let mut local = vault.read().unwrap();
    local.select(crate::storage::Owner {
        user: Id::new_v4(),
        ..owner.clone()
    });
    let mut reopened = State::default();
    let other = local.owner.clone().unwrap();
    reply(
        &mut reopened,
        Request::Restore,
        Reply::SignedIn(other.clone(), Box::new(local.clone())),
    );
    assert!(reopened.voice_off);
    reopened.failed(Request::Profile, Error::Expired);
    assert!(reopened.owner.is_none() && reopened.voice_off);
    let stale = crate::storage::Local {
        voice_off: false,
        ..local.clone()
    };
    reply(
        &mut reopened,
        Request::Restore,
        Reply::SignedIn(other.clone(), Box::new(stale)),
    );
    assert!(reopened.voice_off, "A failed save can't turn voice back on");

    vault.save(&local).unwrap();
    vault.forget_deleted(&other).unwrap();
    assert!(vault.read().unwrap().voice_off);

    let before: crate::storage::Local = serde_json::from_value(serde_json::json!({
        "web": null, "owner": null, "journal": crate::journal::Journal::default()
    }))
    .unwrap();
    assert!(!before.voice_off, "An update leaves voice on");
}

#[test]
fn a_late_save_after_expiry_keeps_work_private_until_the_newest_revision_is_safe() {
    let mut s = signed_in();
    s.quick(Kind::Diaper);
    let owner = s.owner.clone();
    let pending = s.journal.outbox[0].id;
    s.revision = 2;
    s.saving = true;
    s.failed(Request::Profile, Error::Expired);
    assert!(s.recovering());
    assert!(s.owner.is_none() && s.journal.profile.is_none() && s.events().is_empty());
    assert!(s.recovery_owner == owner);
    assert_eq!(s.journal.outbox[0].id, pending);
    assert!(!s.saved(1, true));
    assert!(s.saving && s.recovering());
    assert!(s.saved(2, false));
    assert!(s.unsaved && s.can_retry_startup());
    assert!(s.recovering());
    assert_eq!(s.journal.outbox[0].id, pending);
    s.open_link(s.web.join("/dashboard/growth").unwrap().as_str());
    assert_eq!(s.page, Page::Loading);
    assert!(s.saved(2, true));
    assert_eq!(s.page, Page::Login);
    assert!(!s.recovering());
    assert!(s.journal.outbox.is_empty() && s.owner.is_none());
}

#[test]
fn storage_retry_writes_an_expired_caregivers_outbox_to_its_original_account() {
    use std::sync::{Arc, mpsc};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data");
    std::fs::write(&path, "directory unavailable").unwrap();
    let vault = Vault::isolated(path.clone());
    let mut s = signed_in();
    let owner = s.owner.clone();
    let (wake, notice) = mpsc::channel();
    s.engine = Some(Engine::new(
        vault.clone(),
        Arc::new(move || {
            let _ = wake.send(());
        }),
    ));
    s.now = Utc::now();
    s.next_refresh = s.now + TimeDelta::minutes(10);
    s.quick(Kind::Diaper);
    let pending = s.journal.outbox[0].id;
    notice.recv_timeout(Duration::from_secs(5)).unwrap();
    s.poll(0., &mut Tx::default());
    assert!(s.unsaved && s.current.is_none());
    s.failed(Request::Profile, Error::Expired);
    assert!(s.recovering() && s.can_retry_startup());
    std::fs::remove_file(path).unwrap();
    s.retry(None);
    notice.recv_timeout(Duration::from_secs(5)).unwrap();
    s.poll(0., &mut Tx::default());
    assert_eq!(s.page, Page::Login);
    assert!(s.journal.outbox.is_empty());
    let local = vault.read().unwrap();
    assert!(local.owner == owner);
    assert_eq!(local.journal.outbox[0].id, pending);
    assert!(local.journal.profile.is_none() && local.journal.recent.is_empty());
}

#[test]
fn growth_distinguishes_failed_request_from_confirmed_empty_measurements() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    s.journal.growth.clear();
    s.tab(Page::Growth);
    s.failed(Request::Growth(baby), Error::Unavailable);
    assert!(s.growth_failed.contains(&baby));
    assert!(!s.journal.growth.contains_key(&baby));
    reply(&mut s, Request::Growth(baby), Reply::Growth(vec![]));
    assert!(s.growth_failed.is_empty());
    assert_eq!(s.journal.growth.get(&baby), Some(&vec![]));
}

#[test]
fn return_to_a_week_reuses_its_snapshot_and_revalidates_it() {
    let mut s = signed_in();
    s.tab(Page::History);
    s.history_tab(History::Week);
    let first = s.week;
    let events = s.events();
    let request = s.requests.pop_back().unwrap();
    reply(&mut s, request, Reply::Events(events));
    assert!(!s.period_events().is_empty());
    s.choose_week(first - Days::new(7));
    assert!(s.period_events().is_empty());
    s.choose_week(first);
    assert!(s.reading);
    assert!(!s.period_events().is_empty());
    let baby = s.journal.selected.unwrap();
    s.reconcile_ranges(baby, &[]);
    assert!(s.period_events().is_empty());
}

#[test]
fn newly_added_baby_receives_pending_history_link_after_onboarding() {
    let mut signed = signed_in();
    let mut profile = signed.journal.profile.take().unwrap();
    let baby = profile.my_babies.remove(0);
    let mut s = State {
        page: Page::Login,
        now: signed.now,
        ..State::default()
    };
    let link = s.web.join("/history/list?date=2026-10-01").unwrap();
    s.open_link(link.as_str());
    reply(
        &mut s,
        Request::Verify(String::new()),
        Reply::SignedIn(signed.owner.unwrap(), Box::default()),
    );
    reply(&mut s, Request::Profile, Reply::Profile(profile));
    reply(
        &mut s,
        Request::SaveBaby {
            id: None,
            fields: serde_json::json!({}),
        },
        Reply::Baby(baby),
    );
    assert_eq!(s.page, Page::History);
    assert_eq!(s.day, Some("2026-10-01".parse().unwrap()));
}

#[test]
fn removing_the_last_child_opens_restore_and_restoring_reselects_it() {
    let mut s = signed_in();
    let mut profile = s.journal.profile.clone().unwrap();
    let baby = profile.my_babies.remove(0);
    profile.archived_babies.push(baby.clone());
    reply(&mut s, Request::Profile, Reply::Profile(profile.clone()));
    assert_eq!(s.journal.selected, None);
    assert_eq!(s.page, Page::Setting(Setting::Family));
    assert_eq!(s.trail(), [Page::Settings]);
    assert!(!s.journal.recent.contains_key(&baby.id));
    profile.archived_babies.clear();
    profile.my_babies.push(baby.clone());
    reply(&mut s, Request::Profile, Reply::Profile(profile));
    assert_eq!(s.page, Page::Home);
    assert_eq!(s.journal.selected, Some(baby.id));
}

#[test]
fn android_commands_are_bound_to_selection_and_timer_segment() {
    let mut s = signed_in();
    s.journal.recent.values_mut().for_each(Vec::clear);
    let command = |s: &State, k: &str, a: &str| s.controls()[k][a].as_str().unwrap().to_owned();
    let feed = command(&s, "feed", "create");
    let owner = s.owner.clone();
    s.owner = None;
    assert!(!s.control(&feed));
    s.owner = owner;
    assert!(s.control(&feed));
    assert!(!s.control(&feed));
    assert_eq!(s.controls()["feed"]["side"], "Left");
    s.now += TimeDelta::minutes(1);
    let switch = command(&s, "feed", "switch");
    assert!(s.control(&switch));
    assert!(!s.control(&switch));
    assert_eq!(s.controls()["feed"]["side"], "Right");
    s.now += TimeDelta::minutes(2);
    assert!(s.control(&command(&s, "feed", "toggle")));
    assert_eq!(s.controls()["feed"]["elapsed"], "2:00");
    s.now += TimeDelta::minutes(5);
    assert!(s.control(&command(&s, "feed", "toggle")));
    assert!(s.control(&command(&s, "feed", "finish")));
    assert!(s.events().iter().all(|e| !e.running()));
    let diaper = command(&s, "diaper", "create");
    assert!(s.control(&diaper));
    assert!(!s.control(&diaper));
    assert!(!s.control(&command(&s, "diaper", "create")));
}

#[test]
fn android_live_updates_follow_the_active_caregivers_timer_segment() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    s.journal.recent.insert(baby, vec![]);
    s.offline = true;
    s.journal.clock_offset_ms = 90_000;
    let timers = |s: &State| s.shown_controls()["timers"].clone();
    let tag = format!("{}/sleep", s.control_scope(baby).unwrap());
    s.quick(Kind::Sleep);
    assert_eq!(timers(&s)[&tag]["start"], s.now.timestamp_millis() - 90_000);
    assert_eq!(timers(&s)[&tag]["liveUpdate"], true);
    s.now += TimeDelta::minutes(1);
    assert!(s.control(timers(&s)[&tag]["toggle"].as_str().unwrap()));
    assert_eq!(timers(&s)[&tag]["liveUpdate"], false);
    assert!(s.control(timers(&s)[&tag]["toggle"].as_str().unwrap()));
    assert_eq!(timers(&s)[&tag]["liveUpdate"], true);
    assert!(s.control(timers(&s)[&tag]["finish"].as_str().unwrap()));
    assert!(timers(&s).as_object().unwrap().is_empty());
}

#[test]
fn only_timers_started_here_request_live_updates_after_sync() {
    let mut restored = signed_in();
    let baby = restored.journal.selected.unwrap();
    let me = restored.owner.as_ref().unwrap().user;
    let now = restored.now;
    let tag = format!("{}/pump", restored.control_scope(baby).unwrap());
    restored.journal.recent.insert(baby, vec![]);
    restored.quick(Kind::Pump);
    let pending = restored.journal.outbox[0].clone();
    let id = pending.change.event().id;
    let mut saved = pending.change.event().clone();
    saved.version = Some(1);
    restored
        .journal
        .acknowledge(pending.id, Some(saved))
        .unwrap();
    let disk = serde_json::to_vec(&restored.journal.snapshot()).unwrap();
    restored.journal = serde_json::from_slice(&disk).unwrap();
    assert!(restored.journal.outbox.is_empty());
    for (segment, author, start, eligible) in [
        (id, Some(me), now, true),
        (Id::new_v4(), Some(me), now, false),
        (id, None, now, false),
        (id, Some(Id::new_v4()), now, false),
        (id, Some(me), now + TimeDelta::hours(1), false),
    ] {
        let event = crate::model::Event {
            id: segment,
            baby_id: baby,
            paused: false,
            version: Some(1),
            logged_by_id: author,
            created_at: Some(now),
            started_at: start,
            ended_at: None,
            details: crate::model::Details::inferred(Kind::Pump, &[]),
        };
        restored.journal.recent.insert(baby, vec![event]);
        let timer = &restored.shown_controls()["timers"][&tag];
        assert_eq!(timer["liveUpdate"], eligible);
        assert_eq!(timer["canPin"], !eligible && start <= now);
        assert!(timer["finish"].is_string());
    }
}

#[test]
fn partner_pinning_follows_the_tapped_baby_and_rejects_stale_or_hidden_timers() {
    let mut s = signed_in();
    s.os = crate::platform::Os::Android;
    s.timers_allowed = Some(true);
    let baby = s.journal.selected.unwrap();
    let mut profile = s.journal.profile.clone().unwrap();
    let mut other = profile.my_babies[0].clone();
    other.id = Id::new_v4();
    profile.my_babies.push(other.clone());
    s.journal.set_profile(profile.clone());
    let mut feed = s.events()[0].clone();
    feed.ended_at = None;
    feed.version = Some(1);
    feed.logged_by_id = Some(Id::new_v4());
    s.journal.recent.insert(baby, vec![feed.clone()]);
    let tag = format!("{}/feed", s.control_scope(baby).unwrap());
    let other_tag = format!("{}/feed", s.control_scope(other.id).unwrap());
    feed.baby_id = other.id;
    feed.id = Id::new_v4();
    s.journal.recent.insert(other.id, vec![feed]);
    let tap = format!(
        "timer-open:{}",
        s.shown_controls()["timers"][&other_tag]["finish"]
            .as_str()
            .unwrap()
    );
    assert!(!s.control(&tap));
    s.live_updates_allowed = true;
    s.journal.prefs.timer_status_bar = false;
    assert!(!s.control(&tap));
    s.journal.prefs.timer_status_bar = true;
    s.toggle_timer(Kind::Feed);
    assert!(!s.control(&tap));
    s.toggle_timer(Kind::Feed);
    assert!(s.journal.prefs.pin_partner_timers.is_empty());
    assert!(s.control(&tap));
    s.confirm(Confirm::PinPartnerTimers(other.id));
    assert_eq!(s.journal.selected, Some(baby));
    assert_eq!(s.shown_controls()["timers"][&other_tag]["autoPin"], true);
    assert!(s.shown_controls()["timers"][&tag]["autoPin"].is_null());
    let old = s.shown_controls()["timers"][&tag]["finish"]
        .as_str()
        .unwrap()
        .to_owned();
    s.journal.recent.get_mut(&baby).unwrap()[0].id = Id::new_v4();
    assert!(!s.control(&format!("timer-open:{old}")));
    s.journal.recent.get_mut(&other.id).unwrap()[0].id = Id::new_v4();
    assert_eq!(s.shown_controls()["timers"][&other_tag]["autoPin"], true);
    s.journal.recent.get_mut(&other.id).unwrap()[0].logged_by_id = Some(profile.me.id);
    assert!(s.shown_controls()["timers"][&other_tag]["autoPin"].is_null());
    profile.my_babies.pop();
    s.journal.set_profile(profile);
    assert!(s.journal.prefs.pin_partner_timers.is_empty());
}

#[test]
fn android_notification_targets_original_baby_while_tiles_follow_selection() {
    let mut s = signed_in();
    let first = s.journal.selected.unwrap();
    s.journal.recent.insert(first, vec![]);
    let mut second = s.baby().unwrap().clone();
    second.id = Id::new_v4();
    second.name = "Other".into();
    s.journal.recent.insert(second.id, vec![]);
    s.journal
        .profile
        .as_mut()
        .unwrap()
        .my_babies
        .push(second.clone());
    let start = s.controls()["sleep"]["create"].as_str().unwrap().to_owned();
    let diaper = s.controls()["diaper"]["create"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(s.control(&start));
    let finish = s.controls()["sleep"]["finish"].as_str().unwrap().to_owned();
    s.journal.selected = Some(second.id);
    assert!(!s.control(&diaper));
    assert!(!s.control(&format!("selected/{finish}")));
    assert!(s.control(s.controls()["sleep"]["create"].as_str().unwrap()));
    assert_eq!(s.controls()["timers"].as_object().unwrap().len(), 2);
    assert!(s.control(&finish));
    assert!(!s.control(&finish));
    assert_eq!(s.journal.selected, Some(second.id));
    assert_eq!(s.controls()["timers"].as_object().unwrap().len(), 1);
    assert!(s.events()[0].running());
    s.journal.selected = Some(first);
    assert!(!s.events()[0].running());
}

#[test]
fn android_offline_restore_keeps_acknowledged_timer_and_validates_server() {
    let mut s = signed_in();
    let baby_id = s.journal.selected.unwrap();
    let event = crate::model::Event {
        paused: false,
        version: None,
        logged_by_id: None,
        created_at: None,
        id: Id::new_v4(),
        baby_id,
        started_at: s.now,
        ended_at: None,
        details: crate::model::Details::inferred(Kind::Pump, &[]),
    };
    s.journal.recent.insert(baby_id, vec![event]);
    let switch = s.controls()["pump"]["switch"].as_str().unwrap().to_owned();
    s.journal =
        serde_json::from_value(serde_json::to_value(s.journal.snapshot()).unwrap()).unwrap();
    s.offline = true;
    let server = s.owner.as_ref().unwrap().server.clone();
    s.owner.as_mut().unwrap().server.api = server.api.join("/different").unwrap();
    assert!(!s.control(&switch));
    s.owner.as_mut().unwrap().server = server;
    assert!(s.control(&switch));
    assert_eq!(s.journal.outbox.len(), 2);
    assert_eq!(s.controls()["pump"]["side"], "Left");
    assert!(!s.control(&switch));
    assert!(s.control(s.controls()["pump"]["toggle"].as_str().unwrap()));
    let paused = s.controls()["pump"]["finish"].as_str().unwrap().to_owned();
    assert!(s.control(&paused));
    assert!(!s.control(&paused));
    assert!(s.journal.paused.is_empty());
}

#[test]
fn a_hidden_timer_leaves_notifications_and_live_activities_but_keeps_running() {
    use crate::app::shortcuts::bridge::activity_snapshot;
    let mut s = signed_in();
    s.shortcut("sleep", "");
    s.shortcut("breast", "left");
    let shown = |s: &State| {
        let android = s.shown_controls()["timers"].as_object().unwrap().len();
        let ios: serde_json::Value = serde_json::from_str(&activity_snapshot(s)).unwrap();
        (android, ios["timers"].as_array().unwrap().len())
    };
    assert_eq!(shown(&s), (2, 2));
    let finish = s.controls()["sleep"]["finish"].as_str().unwrap().to_owned();
    s.toggle_timer(Kind::Sleep);
    assert_eq!(shown(&s), (1, 1));
    let ios: serde_json::Value = serde_json::from_str(&activity_snapshot(&s)).unwrap();
    assert_eq!(ios["kinds"], serde_json::json!(["Feed", "Pump"]));
    assert_eq!(ios["timers"][0]["kind"], "Feed");
    assert_eq!(s.events().iter().filter(|e| e.running()).count(), 2);
    assert!(s.shown_controls()["sleep"]["finish"].is_string());
    assert!(s.control(&finish), "A tap already on its way still counts");
    assert_eq!(s.events().iter().filter(|e| e.running()).count(), 1);
    s.toggle_timer(Kind::Feed);
    s.toggle_timer(Kind::Pump);
    assert_eq!(shown(&s), (0, 0));
}

#[test]
fn preferences_saved_before_timer_settings_keep_every_timer_visible() {
    let saved = r#"{"ounces":true,"station":false,"actions":["feed"]}"#;
    let prefs: crate::model::Preferences = serde_json::from_str(saved).unwrap();
    assert_eq!(prefs.timers, Kind::TIMED);
    assert!(prefs.reminders.is_empty());
    assert!(!prefs.night_mode);
    assert!(!prefs.lock_screen_details);
    assert!(prefs.timer_status_bar);
    assert!(!prefs.partner_push);
}

#[test]
fn ios_shortcuts_wait_for_confirmed_timers_after_offline_restore() {
    use crate::app::shortcuts::bridge::activity_snapshot;
    let mut original = signed_in();
    let baby = original.journal.selected.unwrap();
    let zone = "America/New_York";
    original.quick(Kind::Sleep);
    let sleep = original
        .events()
        .into_iter()
        .find(crate::model::Event::running)
        .unwrap();
    original.journal.outbox.clear();
    original.journal.recent.insert(baby, vec![sleep.clone()]);
    for retain in [false, true] {
        let mut s = State::default();
        let mut journal = original.journal.snapshot();
        if !retain {
            journal.recent.insert(baby, vec![]);
        }
        let local = Local {
            journal,
            ..Default::default()
        };
        reply(
            &mut s,
            Request::Restore,
            Reply::SignedIn(original.owner.clone().unwrap(), Box::new(local)),
        );
        s.failed(Request::Recent(baby), Error::Unavailable);
        let command = format!("{}/{}", s.control_scope(baby).unwrap(), sleep.id);
        for (action, value) in [
            ("elapsed", zone),
            ("finishSleep", ""),
            ("switch", ""),
            ("liveStop", &command),
            ("sleep", ""),
            ("pump", ""),
            ("breast", "left"),
        ] {
            assert!(s.shortcut(action, value).contains("Reconnect"), "{action}");
        }
        let snapshot: serde_json::Value = serde_json::from_str(&activity_snapshot(&s)).unwrap();
        assert!(snapshot["commands"]["sleep"].is_null());
        assert!(s.journal.outbox.is_empty());
        if !retain {
            let stale = s.controls()["sleep"]["create"].as_str().unwrap().to_owned();
            s.shortcut("widget", &stale);
            assert!(s.journal.outbox.is_empty());
        }
        s.shortcut("widget", snapshot["commands"]["diaper"].as_str().unwrap());
        s.shortcut("milk", "45");
        s.shortcut("bottle", "60");
        assert_eq!(s.journal.outbox.len(), 3);
        s.wake_replay();
        assert!(s.replay_pending());
        assert!(s.shortcut("elapsed", zone).contains("Reconnect"));
        s.failed(Request::Recent(baby), Error::Unauthorized);
        s.failed(Request::Recent(baby), Error::Unavailable);
        assert!(s.shortcut("elapsed", zone).contains("access"));
        s.shortcut("diaper", "wet");
        assert_eq!(s.journal.outbox.len(), 3);
        let denied: serde_json::Value = serde_json::from_str(&activity_snapshot(&s)).unwrap();
        assert!(denied["commands"]["diaper"].is_null());
        reply(&mut s, Request::Recent(baby), Reply::Events(vec![]));
        assert_eq!(s.shortcut("elapsed", zone), "No timers running.");
        let restored: serde_json::Value = serde_json::from_str(&activity_snapshot(&s)).unwrap();
        s.shortcut("widget", restored["commands"]["sleep"].as_str().unwrap());
        assert_eq!(s.journal.outbox.len(), 4);
    }
}

#[test]
fn ios_local_timer_controls_work_during_a_gap_without_claiming_other_timers_are_absent() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    s.shortcut("breast", "left");
    s.shortcut("sleep", "");
    let sleep = s
        .events()
        .into_iter()
        .find(|e| e.running() && e.kind() == Kind::Sleep)
        .unwrap();
    s.failed(Request::Recent(baby), Error::Unavailable);
    let elapsed = s.shortcut("elapsed", "America/New_York");
    assert!(
        elapsed.contains("feed timer")
            && elapsed.contains("sleep timer")
            && elapsed.contains("Reconnect")
    );
    let feed = s
        .events()
        .into_iter()
        .find(|e| e.running() && e.kind() == Kind::Feed)
        .unwrap();
    let switch = format!("{}/{}", s.control_scope(baby).unwrap(), feed.id);
    assert!(s.shortcut("liveSwitch", &switch).contains("Switched"));
    let command = format!("{}/{}", s.control_scope(baby).unwrap(), sleep.id);
    assert!(s.shortcut("liveStop", &command).contains("finished"));
    assert!(s.shortcut("sleep", "").contains("Reconnect"));
    assert!(s.shortcut("pump", "").contains("Reconnect"));
    assert_eq!(s.events().iter().filter(|e| e.running()).count(), 1);
}

#[test]
fn ios_replay_receipt_does_not_confirm_other_timers() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    s.shortcut("pump", "");
    let op = s.journal.outbox[0].clone();
    let timer = op.change.event().clone();
    s.failed(Request::Recent(baby), Error::Unavailable);
    s.wake_replay();
    let request = Request::Write(Box::new(op), s.now);
    reply(&mut s, request, Reply::Written(Some(timer.clone())));
    assert!(!s.replay_pending());
    assert!(s.shortcut("sleep", "").contains("Reconnect"));
    assert!(
        s.shortcut("stop", &timer.id.to_string())
            .contains("Reconnect")
    );
    assert_eq!(
        s.shortcut("elapsed", "America/New_York"),
        "Reconnect to Bubsie to check for timers."
    );
    reply(&mut s, Request::Recent(baby), Reply::Events(vec![timer]));
    assert!(
        s.shortcut("elapsed", "America/New_York")
            .contains("pump timer")
    );
    assert!(s.shortcut("sleep", "").contains("started"));
}

#[test]
fn relaunch_restores_synced_timers_then_reconciles_other_babies() {
    use crate::app::shortcuts::bridge::activity_snapshot;
    let mut original = signed_in();
    let first = original.journal.selected.unwrap();
    original.quick(Kind::Sleep);
    let timer = original
        .events()
        .into_iter()
        .find(crate::model::Event::running)
        .unwrap();
    original.journal.outbox.clear();
    original.journal.recent.insert(first, vec![timer.clone()]);
    let profile = original.journal.profile.as_mut().unwrap();
    let mut other = profile.my_babies[0].clone();
    other.id = Id::new_v4();
    let second = other.id;
    profile.my_babies.push(other);
    original.journal.selected = Some(second);
    original.journal.recent.insert(second, vec![]);
    let scope = original.control_scope(first).unwrap();
    let owner = original.owner.unwrap();
    let local = Local {
        journal: original.journal.snapshot(),
        ..Default::default()
    };
    assert_eq!(local.journal.recent[&first], vec![timer.clone()]);
    let mut s = State::default();
    reply(
        &mut s,
        Request::Restore,
        Reply::SignedIn(owner, Box::new(local)),
    );
    for baby in [first, second] {
        assert_eq!(
            s.requests
                .iter()
                .filter(|r| matches!(r, Request::Recent(id) if *id == baby))
                .count(),
            1
        );
    }
    reply(&mut s, Request::Recent(second), Reply::Events(vec![]));
    assert!(activity_snapshot(&s).contains(&scope));
    reply(
        &mut s,
        Request::Recent(first),
        Reply::Events(vec![timer.clone()]),
    );
    assert!(activity_snapshot(&s).contains(&timer.id.to_string()));
    assert_eq!(s.journal.selected, Some(second));
    s.requests.clear();
    s.refresh();
    assert!(
        s.requests
            .iter()
            .any(|r| matches!(r, Request::Recent(id) if *id == first))
    );
    s.failed(Request::Recent(first), Error::Unavailable);
    assert!(
        s.shortcut("stop", &timer.id.to_string())
            .contains("Reconnect")
    );
    let mut stopped = timer.clone();
    stopped.ended_at = Some(s.now);
    reply(&mut s, Request::Recent(first), Reply::Events(vec![stopped]));
    assert!(!activity_snapshot(&s).contains(&scope));
    assert!(
        s.shortcut("stop", &timer.id.to_string())
            .contains("isn’t running")
    );
    assert!(s.journal.outbox.is_empty());
    let timer_id = timer.id.to_string();
    reply(
        &mut s,
        Request::Recent(first),
        Reply::Events(vec![timer.clone()]),
    );
    s.failed(Request::Recent(first), Error::Unauthorized);
    assert!(!activity_snapshot(&s).contains(&timer_id));
    assert!(s.shortcut("stop", &timer_id).contains("isn’t running"));
    reply(&mut s, Request::Recent(first), Reply::Events(vec![timer]));
    let mut profile = s.journal.profile.clone().unwrap();
    profile.my_babies.retain(|b| b.id != first);
    reply(&mut s, Request::Profile, Reply::Profile(profile));
    assert!(!activity_snapshot(&s).contains(&scope));
    assert!(!activity_snapshot(&s).contains(&timer_id));
}

#[test]
fn widget_commands_are_bound_to_the_original_owner_and_consumed_once() {
    let mut s = signed_in();
    let snapshot = crate::app::shortcuts::bridge::activity_snapshot(&s);
    let data: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let command = data["commands"]["diaper"].as_str().unwrap();
    let owner = s.owner.clone().unwrap();
    assert!(!snapshot.contains(&owner.user.to_string()));
    assert!(!snapshot.contains(owner.server.web.as_str()));
    s.owner.as_mut().unwrap().server.api = s.web.join("/another/graphql").unwrap();
    s.shortcut("widget", command);
    assert!(s.journal.outbox.is_empty());
    s.owner = Some(owner);
    s.shortcut("widget", command);
    s.shortcut("widget", command);
    assert_eq!(s.journal.outbox.len(), 1);
    assert_eq!(s.controls()["replayPending"], true);
    s.control("replay");
    assert_eq!(s.journal.outbox.len(), 1);
}

#[test]
fn live_activity_commands_reject_wrong_scope_and_repeated_stop() {
    let mut s = signed_in();
    s.shortcut("sleep", "");
    let event = s.events()[0].clone();
    let command = format!("{}/{}", s.control_scope(event.baby_id).unwrap(), event.id);
    s.shortcut("liveStop", &format!("other/{}", event.id));
    assert!(s.events()[0].running());
    s.shortcut("liveStop", &command);
    assert!(!s.events()[0].running());
    let count = s.journal.outbox.len();
    s.shortcut("liveStop", &command);
    assert_eq!(s.journal.outbox.len(), count);
}

#[test]
fn queued_widget_tap_cannot_follow_a_removed_child_to_the_next_child() {
    let mut s = signed_in();
    let diaper = |s: &State| {
        s.controls()["diaper"]["create"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let tap = diaper(&s);
    let mut profile = s.journal.profile.clone().unwrap();
    let removed = profile.my_babies.remove(0);
    let mut next = removed.clone();
    next.id = Id::new_v4();
    next.name = "River".into();
    let next_id = next.id;
    profile.archived_babies.push(removed);
    profile.my_babies.push(next);
    reply(&mut s, Request::Profile, Reply::Profile(profile));
    assert_eq!(s.journal.selected, Some(next_id));
    assert!(s.widget_loading());
    assert!(s.widget().is_none());
    reply(&mut s, Request::Recent(next_id), Reply::Events(vec![]));
    assert!(!s.widget_loading());
    assert!(!s.control(&tap));
    assert!(s.journal.outbox.is_empty());
    let fresh = diaper(&s);
    assert!(s.control(&fresh));
    assert_eq!(s.journal.outbox[0].change.event().baby_id, next_id);
}

#[test]
fn widget_waits_for_recent() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    s.begin_recent(baby);
    assert!(s.widget_loading());
    s.finish_recent(baby);
    assert!(!s.widget_loading());
}

#[test]
fn a_paused_feed_changed_to_solid_is_no_longer_a_timer_to_resume() {
    let mut s = signed_in();
    s.journal.recent.values_mut().for_each(Vec::clear);
    s.quick(Kind::Feed);
    s.now += TimeDelta::minutes(1);
    let controls = s.controls();
    assert!(s.control(controls["feed"]["toggle"].as_str().unwrap()));
    let paused = s.controls();
    assert_eq!(paused["timers"].as_object().unwrap().len(), 1);
    s.edit(s.events()[0].id);
    s.set_feed(crate::model::Feed::Solid { food_desc: None });
    s.save_entry();
    let controls = s.controls();
    assert!(controls["timers"].as_object().unwrap().is_empty());
    assert!(!s.control(paused["feed"]["toggle"].as_str().unwrap()));
    assert!(controls["feed"]["create"].is_string());
}

#[test]
fn removal_clears_native_surfaces_and_rejects_stale_commands_before_refresh() {
    use crate::app::shortcuts::bridge::activity_snapshot;
    let mut s = signed_in();
    let id = s.journal.selected.unwrap();
    s.journal.recent.values_mut().for_each(Vec::clear);
    s.quick(Kind::Sleep);
    let timer = s.events()[0].id;
    let controls = s.controls();
    let finish = controls["sleep"]["finish"].as_str().unwrap();
    let create = controls["diaper"]["create"].as_str().unwrap();
    assert!(activity_snapshot(&s).contains(&timer.to_string()));
    s.journal.paused.insert(timer);
    let before = s.journal.outbox.len();
    reply(
        &mut s,
        Request::Archive(id, "Olive".into(), Some("Olive".into())),
        Reply::Ok,
    );
    assert!(s.widget().is_none());
    assert!(s.controls()["timers"].as_object().unwrap().is_empty());
    assert!(!s.journal.paused.contains(&timer));
    assert!(!activity_snapshot(&s).contains(&timer.to_string()));
    assert!(!s.control(finish));
    assert!(!s.control(create));
    assert!(
        s.shortcut("stop", &timer.to_string())
            .contains("isn’t running")
    );
    assert_eq!(s.journal.outbox.len(), before);
    assert!(s.journal.ready(s.now).is_none());
}

#[test]
fn network_failure_delays_only_that_event_and_reconnect_preserves_undo() {
    let mut s = signed_in();
    s.quick(Kind::Diaper);
    let first = s.journal.outbox[0].clone();
    s.failed(
        Request::Write(Box::new(first.clone()), s.now),
        Error::Unavailable,
    );
    let delay = s.journal.outbox[0].due - s.now;
    assert!((1000..=2000).contains(&delay.num_milliseconds()));
    assert!(s.journal.ready(s.now).is_none());
    s.quick(Kind::Diaper);
    assert_ne!(s.journal.ready(s.now).unwrap().id, first.id);
    s.discard(first.change.event().id);
    let deadline = s.journal.outbox.last().unwrap().due;
    s.wake_replay();
    assert_eq!(s.journal.ready(s.now).unwrap().id, first.id);
    assert_eq!(s.journal.outbox.last().unwrap().due, deadline);
}

#[test]
fn deletion_uses_the_revision_the_caregiver_reviewed() {
    let mut s = signed_in();
    let baby = s.journal.selected.unwrap();
    let row = &mut s.journal.recent.get_mut(&baby).unwrap()[0];
    row.version = Some(1);
    let id = row.id;
    s.edit(id);
    s.journal.recent.get_mut(&baby).unwrap()[0].version = Some(2);
    s.delete_current();
    s.delete_current();
    let pending = s.journal.pending(id).unwrap();
    assert!(matches!(pending.change, Change::Delete(_)));
    assert_eq!(pending.base, Some(1));
}

#[test]
fn draft_opened_before_create_ack_keeps_the_expected_revision() {
    let mut s = signed_in();
    s.quick(Kind::Diaper);
    let op = s.journal.outbox[0].clone();
    let mut saved = op.change.event().clone();
    s.edit(saved.id);
    saved.version = Some(1);
    let request = Request::Write(Box::new(op), s.now);
    reply(&mut s, request, Reply::Written(Some(saved.clone())));
    s.fields.set("notes", "Changed during upload");
    s.save_entry();
    assert_eq!(s.journal.pending(saved.id).unwrap().base, Some(1));
}

#[test]
fn delayed_receipt_outside_history_does_not_remove_a_newer_row() {
    let mut s = signed_in();
    s.quick(Kind::Diaper);
    let op = s.journal.outbox[0].clone();
    let mut saved = op.change.event().clone();
    saved.version = Some(1);
    let mut newer = saved.clone();
    newer.version = Some(2);
    newer.started_at -= TimeDelta::days(3);
    newer.ended_at = Some(newer.started_at);
    s.range = Some(Period {
        baby: newer.baby_id,
        from: newer.started_at - TimeDelta::hours(1),
        to: newer.started_at + TimeDelta::hours(1),
        events: vec![newer.clone()],
    });
    let request = Request::Write(Box::new(op), s.now);
    reply(&mut s, request, Reply::Written(Some(saved)));
    assert_eq!(s.range.unwrap().events, vec![newer]);
}

#[test]
fn delayed_receipt_cannot_restore_a_moved_event_to_an_empty_period() {
    let mut s = signed_in();
    s.quick(Kind::Diaper);
    let op = s.journal.outbox[0].clone();
    let mut saved = op.change.event().clone();
    saved.version = Some(1);
    let mut newer = saved.clone();
    newer.version = Some(2);
    newer.started_at += TimeDelta::days(1);
    newer.ended_at = Some(newer.started_at);
    s.range = Some(Period {
        baby: saved.baby_id,
        from: saved.started_at - TimeDelta::hours(1),
        to: saved.started_at + TimeDelta::hours(1),
        events: vec![],
    });
    s.cached_ranges.push_front(Period {
        baby: newer.baby_id,
        from: newer.started_at - TimeDelta::hours(1),
        to: newer.started_at + TimeDelta::hours(1),
        events: vec![newer.clone()],
    });
    let request = Request::Write(Box::new(op), s.now);
    reply(&mut s, request, Reply::Written(Some(saved)));
    assert!(s.range.unwrap().events.is_empty());
    assert_eq!(s.cached_ranges[0].events, vec![newer.clone()]);
    assert!(s.journal.recent[&newer.baby_id].contains(&newer));
    assert!(s.journal.outbox.is_empty());
}

#[test]
fn archived_writes_sleep_until_their_child_returns() {
    let mut s = signed_in();
    let profile = s.journal.profile.clone().unwrap();
    s.quick(Kind::Diaper);
    let pending = s.journal.outbox[0].clone();
    assert!(s.replay_pending());
    let mut empty = profile.clone();
    empty.my_babies.clear();
    s.journal.set_profile(empty);
    assert!(!s.replay_pending());
    s.current = Some(Request::Write(Box::new(pending.clone()), s.now));
    assert!(!s.replay_pending());
    s.current = None;
    s.journal.set_profile(profile);
    assert!(s.replay_pending());
    assert_eq!(s.journal.ready(s.now).unwrap().id, pending.id);
}

#[path = "shortcuts/voice_tests.rs"]
mod voice_tests;

mod ios_bridge {
    use super::*;
    use crate::app::shortcuts::bridge::{poll, reply, submit, test_bridge};

    #[test]
    fn home_needs_both_reads_and_drops_the_previous_family_on_sign_out() {
        let mut s = signed_in();
        let baby = s.journal.selected.unwrap();
        let profile = s.journal.profile.clone().unwrap();
        let recent = s.events();
        let mut tx = Tx::default();
        for _ in 0..2 {
            s.respond(
                Request::Recent(baby),
                Reply::Events(recent.clone()),
                &mut tx,
            );
            assert!(s.ios_home().is_none());
            s.respond(Request::Profile, Reply::Profile(profile.clone()), &mut tx);
            assert!(s.ios_home().is_some());
            s.failed(Request::Profile, Error::Unauthorized);
            assert!(s.ios_home().is_none());
        }
        s.respond(Request::Profile, Reply::Profile(profile), &mut tx);
        s.respond(Request::Recent(baby), Reply::Events(recent), &mut tx);
        assert!(s.ios_home().is_some());
        s.signed_out();
        assert!(s.ios_home().is_none());
    }

    #[test]
    fn home_waits_for_refresh_and_a_durable_offline_write() {
        let _guard = test_bridge();
        let mut s = signed_in();
        let baby = s.journal.selected.unwrap();
        let profile = s.journal.profile.clone().unwrap();
        let mut tx = Tx::default();
        s.respond(Request::Profile, Reply::Profile(profile), &mut tx);
        s.respond(Request::Recent(baby), Reply::Events(s.events()), &mut tx);
        let home = s.ios_home().unwrap();
        let tap = |index: usize| {
            let action = home["actions"][index]["command"].as_str().unwrap();
            format!("{action}/{}", Id::new_v4())
        };
        for (id, index) in [(10, 0), (11, 1)] {
            start(&mut s, id, "widget", &tap(index));
            offline(&mut s);
            assert!(reply(id).unwrap().contains("Reconnect"));
            assert!(s.journal.outbox.is_empty());
        }
        let dir = tempfile::tempdir().unwrap();
        let (wake, notice) = std::sync::mpsc::channel();
        s.engine = Some(Engine::new(
            Vault::isolated(dir.path().to_owned()),
            std::sync::Arc::new(move || {
                let _ = wake.send(());
            }),
        ));
        let diaper = tap(2);
        start(&mut s, 12, "widget", &diaper);
        assert!(s.journal.outbox.is_empty());
        offline(&mut s);
        assert!(s.saving && reply(12).is_none() && s.toast.is_none());
        assert!(s.ios_home().is_none());
        notice.recv_timeout(Duration::from_secs(5)).unwrap();
        let Some(Notice::Stored(revision, success)) = s.engine.as_ref().unwrap().take() else {
            panic!("missing save")
        };
        assert!(success);
        s.saved(revision, success);
        poll(&mut s, false);
        assert_eq!(reply(12).as_deref(), Some("Accepted"));
        assert!(s.replay_pending());
        start(&mut s, 13, "widget", &diaper);
        offline(&mut s);
        assert_ne!(reply(13).as_deref(), Some("Accepted"));
        assert_eq!(s.journal.outbox.len(), 1);
    }

    fn start(s: &mut State, id: u64, action: &str, value: &str) {
        submit(id, action, value);
        assert!(!poll(s, false));
        assert!(s.requests.iter().any(|r| matches!(r, Request::Profile)));
        assert!(s.requests.iter().any(|r| matches!(r, Request::Recent(_))));
    }

    fn finish(s: &mut State, profile_error: Error, recent_error: Error) {
        while let Some(request) = s.requests.pop_front() {
            match request {
                Request::Profile => s.failed(request, profile_error.clone()),
                Request::Recent(_) => s.failed(request, recent_error.clone()),
                Request::TimerDelivery(_) => s.failed(request, Error::Unavailable),
                _ => panic!("unexpected request"),
            }
        }
        assert!(poll(s, false));
    }

    fn offline(s: &mut State) {
        finish(s, Error::Unavailable, Error::Unavailable);
    }

    fn confirm(s: &mut State) {
        while let Some(request) = s.requests.pop_front() {
            let response = match request {
                Request::Profile => Reply::Profile(s.journal.profile.clone().unwrap()),
                Request::Recent(id) => Reply::Events(s.journal.recent[&id].clone()),
                _ => panic!("unexpected request"),
            };
            super::reply(s, request, response);
        }
        assert!(poll(s, false));
    }

    #[test]
    fn lock_screen_starts_one_timer_and_logs_one_wet_diaper_per_tap() {
        use crate::model::{Details, Feed, Side};
        let _guard = test_bridge();
        let mut s = signed_in();
        let first = s.journal.selected.unwrap();
        let mut second = s.baby().unwrap().clone();
        second.id = Id::new_v4();
        let baby = second.id;
        s.journal.profile.as_mut().unwrap().my_babies.push(second);
        s.journal.selected = Some(baby);
        s.journal.recent.insert(baby, vec![]);
        let action = format!("{}/quickCare", s.control_scope(baby).unwrap());
        for (index, kind) in [Kind::Feed, Kind::Sleep, Kind::Diaper]
            .into_iter()
            .enumerate()
        {
            let id = 3 * index as u64 + 1;
            start(&mut s, id, &action, kind.key());
            submit(id + 1, &action, kind.key());
            confirm(&mut s);
            assert!(reply(id).unwrap().contains(kind.label()));
            start(&mut s, id + 2, &action, kind.key());
            s.now += TimeDelta::seconds(4);
            confirm(&mut s);
            assert_eq!(s.journal.outbox.len(), index + 1);
            let event = s.journal.outbox[index].change.event();
            assert_eq!(event.baby_id, baby);
            assert_eq!(event.logged_by_id, Some(s.owner.as_ref().unwrap().user));
            assert_eq!(event.kind(), kind);
            assert_eq!(event.running(), kind != Kind::Diaper);
            assert!(s.toast.as_ref().unwrap().undo.is_some());
        }
        assert!(matches!(
            s.journal.outbox[0].change.event().details,
            Details::Feed {
                feed: Feed::Breast {
                    side: Some(Side::Left)
                },
                ..
            }
        ));
        assert!(matches!(
            s.journal.outbox[2].change.event().details,
            Details::Diaper {
                wet: true,
                soiled: false,
                ..
            }
        ));
        assert!(s.journal.recent[&first].iter().all(|e| e.baby_id == first));
        assert!(s.replay_pending());
    }

    #[test]
    fn lock_screen_does_not_restart_a_timer_finished_during_refresh() {
        let _guard = test_bridge();
        let mut s = signed_in();
        let baby = s.journal.selected.unwrap();
        let action = format!("{}/quickCare", s.control_scope(baby).unwrap());
        let mut timer = s
            .events()
            .into_iter()
            .find(|e| e.kind() == Kind::Sleep)
            .unwrap();
        let finished = timer.ended_at.take();
        s.journal.recent.insert(baby, vec![timer.clone()]);
        start(&mut s, 1, &action, "sleep");
        timer.ended_at = finished;
        s.journal.recent.insert(baby, vec![timer]);
        confirm(&mut s);
        assert!(s.journal.outbox.is_empty());
        assert_eq!(s.toast.as_ref().unwrap().text, reply(1).unwrap());
    }

    #[test]
    fn lock_screen_rejects_malformed_stale_and_unavailable_actions() {
        let _guard = test_bridge();
        for id in 1..=14 {
            let mut s = signed_in();
            let baby = s.journal.selected.unwrap();
            let scope = s.control_scope(baby).unwrap();
            let (scope, command) = match id {
                1 => ("", "diaper"),
                2 => ("wrong", "diaper"),
                3 => (scope.as_str(), ""),
                4 => (scope.as_str(), "pump"),
                5 => (scope.as_str(), "diaper/extra"),
                _ => (scope.as_str(), "diaper"),
            };
            start(&mut s, id, &format!("{scope}/quickCare"), command);
            match id {
                6 => s.owner.as_mut().unwrap().server.api = s.web.join("/other").unwrap(),
                7 => s.journal.prefs.station = true,
                8 => s
                    .journal
                    .profile
                    .as_mut()
                    .unwrap()
                    .household_members
                    .clear(),
                9 => {
                    let child = s.baby().unwrap().clone();
                    s.journal
                        .profile
                        .as_mut()
                        .unwrap()
                        .archived_babies
                        .push(child);
                }
                10 => s.journal.selected = None,
                11 => s.journal.recent.get_mut(&baby).unwrap().clear(),
                12 => s.owner = None,
                _ => {}
            }
            match id {
                13 => finish(&mut s, Error::Unauthorized, Error::Unavailable),
                14 => finish(&mut s, Error::Unavailable, Error::Unauthorized),
                _ => confirm(&mut s),
            }
            assert!(s.journal.outbox.is_empty(), "case {id}");
            let message = reply(id).unwrap();
            assert!(!message.is_empty() && !message.contains("logged"));
            assert!(!message.contains("Olive"));
            assert!(scope.is_empty() || !message.contains(scope));
        }
    }

    #[test]
    fn lock_screen_cold_restore_checks_timers_and_keeps_a_verified_offline_diaper() {
        use crate::app::shortcuts::bridge::latest_commands;
        for before_restore in [true, false] {
            let _guard = test_bridge();
            let original = signed_in();
            let baby = original.journal.selected.unwrap();
            let scope = original.control_scope(baby).unwrap();
            let mut s = State {
                now: original.now,
                os: crate::platform::Os::Ios,
                current: Some(Request::Restore),
                ..Default::default()
            };
            let tap = |scope: &str| {
                for (id, command) in [(1, "sleep"), (2, "feed"), (3, "diaper")] {
                    submit(id, &format!("{scope}/quickCare"), command);
                }
            };
            if before_restore {
                tap(&scope);
                assert!(!poll(&mut s, false));
            }
            let local = Local {
                journal: original.journal.snapshot(),
                ..Default::default()
            };
            let request = s.current.take().unwrap();
            super::reply(
                &mut s,
                request,
                Reply::SignedIn(original.owner.unwrap(), Box::new(local)),
            );
            assert!(!poll(&mut s, true));
            if !before_restore {
                let commands = latest_commands();
                assert!(commands["diaper"].is_null());
                tap(commands["scope"].as_str().unwrap());
                assert!(!poll(&mut s, false));
            }
            offline(&mut s);
            assert!(reply(1).unwrap().contains("Reconnect"));
            assert!(reply(2).unwrap().contains("Reconnect"));
            assert!(reply(3).unwrap().contains("logged"));
            assert_eq!(s.journal.outbox.len(), 1);
            assert_eq!(s.journal.outbox[0].change.event().baby_id, baby);
            assert!(s.replay_pending());
        }
    }

    #[test]
    fn scoped_offline_commands_preserve_pending_timers_and_replay() {
        let _guard = test_bridge();
        let mut s = signed_in();
        let baby = s.journal.selected.unwrap();
        let scope = s.control_scope(baby).unwrap();
        s.shortcut("sleep", "");
        s.shortcut("breast", "left");
        let events = s.events();
        let command = |kind| {
            format!(
                "{scope}/{}",
                events
                    .iter()
                    .find(|e| e.running() && e.kind() == kind)
                    .unwrap()
                    .id
            )
        };
        let diaper = s.controls()["diaper"]["create"]
            .as_str()
            .unwrap()
            .to_owned();
        start(&mut s, 1, &format!("{scope}/diaper"), "wet");
        offline(&mut s);
        assert_eq!(s.journal.outbox.len(), 3, "{:?}", reply(1));
        assert!(reply(1).unwrap().contains("logged"));
        start(&mut s, 2, "liveStop", &command(Kind::Sleep));
        offline(&mut s);
        assert!(reply(2).unwrap().contains("finished"));
        start(&mut s, 3, "liveSwitch", &command(Kind::Feed));
        offline(&mut s);
        assert!(reply(3).unwrap().contains("Switched"));
        assert_eq!(s.events().iter().filter(|e| e.running()).count(), 1);
        let pending = s.journal.outbox.len();
        start(&mut s, 4, "widget", &diaper);
        offline(&mut s);
        assert_eq!(s.journal.outbox.len(), pending);
        let diaper = s.controls()["diaper"]["create"]
            .as_str()
            .unwrap()
            .to_owned();
        start(&mut s, 5, "widget", &diaper);
        offline(&mut s);
        assert_eq!(s.journal.outbox.len(), pending + 1);
        submit(0, "replay", "");
        assert!(poll(&mut s, false));
        assert!(s.replay_pending());
        for (id, action) in [(6, "sleep"), (7, "pump"), (8, "breast"), (9, "elapsed")] {
            start(
                &mut s,
                id,
                &format!("{scope}/{action}"),
                if action == "elapsed" {
                    "America/New_York"
                } else {
                    "left"
                },
            );
            offline(&mut s);
            assert!(reply(id).unwrap().contains("Reconnect"), "{id}");
        }
        assert!(reply(9).unwrap().contains("feed timer"));
        assert_eq!(s.journal.outbox.len(), pending + 1);
    }

    #[test]
    fn an_outdated_server_keeps_a_scoped_diaper_like_an_outage() {
        let _guard = test_bridge();
        let mut s = signed_in();
        let scope = s.control_scope(s.journal.selected.unwrap()).unwrap();
        start(&mut s, 1, &format!("{scope}/diaper"), "wet");
        finish(&mut s, Error::ServerOutdated, Error::ServerOutdated);
        assert!(reply(1).unwrap().contains("logged"));
        assert_eq!(s.journal.outbox.len(), 1);
        assert!(s.replay_pending());
    }

    #[test]
    fn offline_fallback_requires_the_original_membership_and_transient_failure() {
        let _guard = test_bridge();
        for case in 1..=18 {
            let mut s = signed_in();
            let baby = s.journal.selected.unwrap();
            let scope = s.control_scope(baby).unwrap();
            let action = match case {
                1 => "diaper".into(),
                2 => "stale/diaper".into(),
                _ => format!("{scope}/diaper"),
            };
            start(&mut s, case, &action, "wet");
            let mut profile = Error::Unavailable;
            let mut recent = Error::Unavailable;
            match case {
                3 => s.journal.profile = None,
                4 => s.journal.profile.as_mut().unwrap().my_babies.clear(),
                5 => s.journal.prefs.station = true,
                6 => s.owner.as_mut().unwrap().user = Id::new_v4(),
                7 => s.owner.as_mut().unwrap().server.api = s.web.join("/other").unwrap(),
                8 => s.journal.selected = Some(Id::new_v4()),
                9 => profile = Error::Unauthorized,
                10 => profile = Error::Invalid("bad profile"),
                11 => recent = Error::Unauthorized,
                12 => s.journal.profile.as_mut().unwrap().me.id = Id::new_v4(),
                13 => s.web = "https://elsewhere.test".parse().unwrap(),
                14 => recent = Error::Invalid("bad recent"),
                15 => s.journal.profile.as_mut().unwrap().my_household = None,
                16 => s
                    .journal
                    .profile
                    .as_mut()
                    .unwrap()
                    .household_members
                    .clear(),
                17 => {
                    s.journal
                        .profile
                        .as_mut()
                        .unwrap()
                        .my_household
                        .as_mut()
                        .unwrap()
                        .id = Id::new_v4()
                }
                18 => s.page = Page::Station,
                _ => {}
            }
            finish(&mut s, profile, recent);
            assert!(s.journal.outbox.is_empty(), "case {case}");
            assert!(!reply(case).unwrap().contains("logged"));
        }
    }

    #[test]
    fn offline_success_waits_for_the_local_write() {
        let _guard = test_bridge();
        let mut s = signed_in();
        let scope = s.control_scope(s.journal.selected.unwrap()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (wake, notice) = std::sync::mpsc::channel();
        s.engine = Some(Engine::new(
            Vault::isolated(dir.path().to_owned()),
            std::sync::Arc::new(move || {
                let _ = wake.send(());
            }),
        ));
        for (id, action, value) in [
            (1, "bottle", "80"),
            (2, "milk", "80"),
            (3, "quickCare", "diaper"),
        ] {
            start(&mut s, id, &format!("{scope}/{action}"), value);
            offline(&mut s);
            assert!(s.saving && reply(id).is_none());
            notice.recv_timeout(Duration::from_secs(5)).unwrap();
            let Some(Notice::Stored(revision, success)) = s.engine.as_ref().unwrap().take() else {
                panic!("missing save")
            };
            assert!(success);
            s.saved(revision, success);
            poll(&mut s, false);
            assert!(reply(id).unwrap().contains("logged"));
        }
        assert!(s.replay_pending());
    }

    #[test]
    fn only_fresh_reads_can_confirm_absence_or_control_server_timers() {
        let _guard = test_bridge();
        let mut s = signed_in();
        let baby = s.journal.selected.unwrap();
        let scope = s.control_scope(baby).unwrap();
        let elapsed = format!("{scope}/elapsed");
        start(&mut s, 1, &elapsed, "UTC");
        offline(&mut s);
        assert_eq!(
            reply(1).unwrap(),
            "Reconnect to Bubsie to check for timers."
        );
        let sleep = s.controls()["sleep"]["create"].as_str().unwrap().to_owned();
        start(&mut s, 4, "widget", &sleep);
        offline(&mut s);
        assert!(reply(4).unwrap().contains("Reconnect"));
        assert!(s.journal.outbox.is_empty());
        start(&mut s, 2, &elapsed, "UTC");
        let profile = s.journal.profile.clone().unwrap();
        while let Some(request) = s.requests.pop_front() {
            let response = match request {
                Request::Profile => Reply::Profile(profile.clone()),
                Request::Recent(_) => Reply::Events(vec![]),
                _ => unreachable!(),
            };
            s.respond(request, response, &mut Tx::default());
        }
        assert!(poll(&mut s, false));
        assert_eq!(reply(2).unwrap(), "No timers running.");
        s.shortcut("sleep", "");
        let timer = s.events().into_iter().find(|e| e.running()).unwrap();
        s.journal.outbox.clear();
        let value = format!("{scope}/{}", timer.id);
        start(&mut s, 3, "liveStop", &value);
        while let Some(request) = s.requests.pop_front() {
            match request {
                Request::Profile => s.failed(request, Error::Unavailable),
                Request::Recent(_) => {
                    s.respond(
                        request,
                        Reply::Events(vec![timer.clone()]),
                        &mut Tx::default(),
                    );
                }
                _ => unreachable!(),
            }
        }
        assert!(poll(&mut s, false));
        assert!(reply(3).unwrap().contains("Reconnect"));
        assert!(s.journal.outbox.is_empty());
    }

    fn cold_restore(after_snapshot: bool, change_identity: bool) {
        use crate::app::shortcuts::bridge::latest_commands;
        let _guard = test_bridge();
        let mut original = signed_in();
        let baby = original.journal.selected.unwrap();
        let scope = original.control_scope(baby).unwrap();
        original.quick(Kind::Sleep);
        let timer = original.events().into_iter().find(|e| e.running()).unwrap();
        let enqueue = |scope: &str| {
            submit(1, &format!("{scope}/diaper"), "wet");
            submit(2, "liveStop", &format!("{scope}/{}", timer.id));
        };
        let mut s = State {
            os: crate::platform::Os::Ios,
            current: Some(Request::Restore),
            ..Default::default()
        };
        if !after_snapshot {
            enqueue(&scope);
            assert!(!poll(&mut s, false));
        }
        let local = Local {
            journal: original.journal.snapshot(),
            ..Default::default()
        };
        let request = s.current.take().unwrap();
        super::reply(
            &mut s,
            request,
            Reply::SignedIn(original.owner.unwrap(), Box::new(local)),
        );
        assert_eq!(s.waiting_for_recent.unwrap().0, baby);
        assert!(!poll(&mut s, true));
        if after_snapshot {
            let commands = latest_commands();
            assert_eq!(commands["scope"], scope);
            assert!(commands["sleep"].is_null() && commands["diaper"].is_null());
            enqueue(commands["scope"].as_str().unwrap());
            assert!(!poll(&mut s, false));
        }
        if change_identity {
            s.owner.as_mut().unwrap().server.api = s.web.join("/new").unwrap();
        }
        offline(&mut s);
        if change_identity {
            assert_eq!(s.journal.outbox.len(), 1);
            assert!(s.events().iter().any(|e| e.id == timer.id && e.running()));
            assert!(!reply(1).unwrap().contains("logged"));
            assert!(!reply(2).unwrap().contains("finished"));
        } else {
            assert!(reply(1).unwrap().contains("logged"), "{:?}", reply(1));
            assert!(reply(2).unwrap().contains("finished"), "{:?}", reply(2));
            assert!(s.events().iter().any(|e| e.id == timer.id && !e.running()));
            assert_eq!(
                s.journal
                    .outbox
                    .iter()
                    .filter(|op| op.change.event().kind() == Kind::Diaper)
                    .count(),
                1
            );
            assert!(s.replay_pending());
        }
    }

    #[test]
    fn cold_intents_before_first_snapshot() {
        cold_restore(false, false);
    }

    #[test]
    fn cold_intents_after_first_snapshot() {
        cold_restore(true, false);
    }

    #[test]
    fn cold_intents_reject_changed_server() {
        cold_restore(false, true);
    }

    #[test]
    fn cold_snapshot_clears_unverified_scope() {
        use crate::app::shortcuts::bridge::latest_commands;
        let _guard = test_bridge();
        for case in 0..12 {
            let mut s = signed_in();
            let baby = s.journal.selected.unwrap();
            s.begin_recent(baby);
            poll(&mut s, true);
            assert_eq!(latest_commands()["scope"], s.control_scope(baby).unwrap());
            match case {
                0 => s.unsaved = true,
                1 => s.journal.profile = None,
                2 => s.journal.recent.clear(),
                3 => s.web = "https://other.test".parse().unwrap(),
                4 => s.owner.as_mut().unwrap().user = Id::new_v4(),
                5 => s.journal.profile.as_mut().unwrap().my_babies.clear(),
                6 => {
                    let profile = s.journal.profile.as_mut().unwrap();
                    profile.archived_babies.push(profile.my_babies[0].clone());
                }
                7 => s.journal.prefs.station = true,
                8 => {
                    s.timer_gaps.insert(baby, TimerGap::Denied);
                }
                9 => s.owner = None,
                10 => s
                    .journal
                    .profile
                    .as_mut()
                    .unwrap()
                    .household_members
                    .clear(),
                11 => s.journal.selected = None,
                _ => unreachable!(),
            }
            poll(&mut s, true);
            assert!(latest_commands()["scope"].is_null(), "case {case}");
        }
    }
}

#[test]
fn android_forgets_waiting_taps_only_when_the_account_goes() {
    let account = |s: &State| s.control_update(&[]).get("account").cloned();
    let gone = Some(serde_json::Value::Null);
    let mut s = signed_in();
    let mine = account(&s);
    assert!(mine.as_ref().is_some_and(|a| a.is_string()));
    s.journal.selected = Some(Id::new_v4());
    assert_eq!(account(&s), mine);
    s.journal.profile = None;
    assert_eq!(account(&s), mine);

    let web = s.web.clone();
    let mut left = signed_in();
    reply(&mut left, Request::SignOut, Reply::SignedOut(web.clone()));
    assert_eq!(account(&left), gone);
    let mut deleted = signed_in();
    let cleanup_failed = false;
    reply(
        &mut deleted,
        Request::DeleteAccount("123456".into()),
        Reply::AccountDeleted { cleanup_failed },
    );
    assert_eq!(account(&deleted), gone);

    let mut expired = signed_in();
    expired.failed(Request::Profile, Error::Expired);
    assert!(expired.owner.is_none());
    assert_eq!(account(&expired), None);
    let mut restarted = State::default();
    reply(
        &mut restarted,
        Request::Restore,
        Reply::SignedOut(web.clone()),
    );
    assert_eq!(account(&restarted), None);
    let server = |s: &mut State, web: &url::Url| {
        reply(
            s,
            Request::SaveServer(web.clone()),
            Reply::ServerSaved(web.clone()),
        );
    };
    server(&mut expired, &web);
    assert_eq!(account(&expired), None);
    server(
        &mut expired,
        &url::Url::parse("https://family.local:3456").unwrap(),
    );
    assert_eq!(account(&expired), gone);

    let mut other = signed_in();
    other.owner.as_mut().unwrap().user = Id::new_v4();
    assert_ne!(account(&other), mine);
    let mut moved = signed_in();
    moved.owner.as_mut().unwrap().server.web =
        url::Url::parse("https://family.local:3456").unwrap();
    assert_ne!(account(&moved), mine);
}
