//! Exercises the real Bubsie server, PostgreSQL, Mailpit and the mobile transport.
//! Only enabled explicitly, against isolated loopback services.
use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};
use tempfile::TempDir;
use url::Url;

use crate::{
    api::{Api, Error, Reply, Request},
    journal::{Change, Pending},
    model::{Details, Event, Feed, Id, Kind, Profile},
    storage::{Local, Owner, SignInEmail, Vault},
};

pub(crate) fn run(api: &mut Api, request: Request) -> Reply {
    pollster::block_on(api.run(&request)).unwrap()
}

fn service(name: &str) -> Url {
    let url = Url::parse(&std::env::var(name).expect("Use an isolated local stack")).unwrap();
    assert!(matches!(url.host_str(), Some("127.0.0.1" | "localhost")));
    url
}

fn local_web(name: &str) -> Url {
    let web = service(name);
    let mut config = ureq::get(web.join(".well-known/config").unwrap().as_str())
        .call()
        .unwrap();
    let cfg: Value = config.body_mut().read_json().unwrap();
    assert!(matches!(
        Url::parse(cfg["apiUrl"].as_str().unwrap())
            .unwrap()
            .host_str(),
        Some("127.0.0.1" | "localhost")
    ));
    web
}

pub(crate) fn client(temp: &TempDir, name: &str) -> (Api, Vault) {
    let vault = Vault::isolated(temp.path().join(name));
    let mut api = Api::new(vault.clone());
    run(&mut api, Request::SaveServer(local_web("BUBSIE_TEST_WEB")));
    (api, vault)
}

fn mail_text(email: &str, deletion: bool) -> String {
    let mail = service("BUBSIE_TEST_MAIL");
    let mut search = mail.join("api/v1/search").unwrap();
    search
        .query_pairs_mut()
        .append_pair("query", &format!("to:{email}"));
    for _ in 0..40 {
        let mut result = ureq::get(search.as_str()).call().unwrap();
        let list: Value = result.body_mut().read_json().unwrap();
        if let Some(message) = list["messages"].as_array().unwrap().iter().find(|m| {
            m["To"][0]["Address"] == email
                && (m["Subject"] == "Confirm account deletion in Bubsie") == deletion
        }) {
            let id = message["ID"].as_str().unwrap();
            let mut resp = ureq::get(mail.join(&format!("api/v1/message/{id}")).unwrap().as_str())
                .call()
                .unwrap();
            let message: Value = resp.body_mut().read_json().unwrap();
            return message["Text"].as_str().unwrap().to_owned();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("No email was received by Mailpit")
}

pub(crate) fn verify(api: &mut Api, email: &str) -> Option<String> {
    let link = mail_text(email, false)
        .split_whitespace()
        .filter(|s| s.starts_with("http"))
        .find_map(|s| Url::parse(s).ok())
        .unwrap();
    assert_eq!(link.origin(), service("BUBSIE_TEST_WEB").origin());
    let field = |key| {
        link.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.to_string())
    };
    let token = match link.fragment() {
        Some(fragment) => {
            assert_eq!(link.path(), "/auth/verify");
            assert!(link.query().is_none());
            fragment.strip_prefix("token=").unwrap().to_owned()
        }
        None => field("token").unwrap(),
    };
    assert!(matches!(
        run(api, Request::Verify(token)),
        Reply::SignedIn(..)
    ));
    field("join")
}

fn profile(api: &mut Api) -> Profile {
    let Reply::Profile(profile) = run(api, Request::Profile) else {
        panic!("missing profile")
    };
    profile
}

fn write(api: &mut Api, change: Change) -> Option<Event> {
    let request = Request::Write(
        Box::new(Pending {
            attempts: 0,
            predecessor: None,
            base: offline_sync::Mutation::base(&change),
            id: if matches!(change, Change::Create(_)) {
                change.event().id
            } else {
                Id::new_v4()
            },
            change,
            due: Utc::now(),
            error: None,
            unversioned: false,
        }),
        Utc::now(),
    );
    let Reply::Written(saved) = run(api, request) else {
        panic!("unsaved event")
    };
    saved
}

fn transfer_station(temp: &TempDir, caregiver: &mut Api, baby: Id) {
    let original = local_web("BUBSIE_TEST_SECOND_WEB");
    let family = local_web("BUBSIE_TEST_WEB");
    assert_ne!(original.origin(), family.origin());
    let (mut station, vault) = client(temp, "transferred-station");
    let (mut phone, _) = client(temp, "redirect");
    run(&mut station, Request::SaveServer(original.clone()));
    run(&mut phone, Request::SaveServer(original));
    let Reply::Device(link, _) = run(&mut station, Request::Device) else {
        panic!("expected a pairing code")
    };
    let code = link.code;
    run(
        &mut phone,
        Request::Redirect {
            code: code.clone(),
            web: family.clone(),
        },
    );
    assert!(matches!(
        run(&mut phone, Request::CheckRedirect(code.clone())),
        Reply::Pending
    ));
    assert!(matches!(
        run(&mut station, Request::Poll(code.clone())),
        Reply::Redirected(url) if url == family
    ));
    assert!(matches!(
        run(&mut phone, Request::CheckRedirect(code.clone())),
        Reply::Pending
    ));
    let transfer = Request::MoveStation {
        code: code.clone(),
        to: family.clone(),
    };
    let Reply::Device(link, web) = run(&mut station, transfer) else {
        panic!("expected the station to register the same code on the family server")
    };
    assert_eq!(web, family);
    assert_eq!(link.code, code);
    assert!(vault.read_session().unwrap().is_none());
    assert!(matches!(
        run(&mut phone, Request::CheckRedirect(code.clone())),
        Reply::Redirected(url) if url == family
    ));
    run(caregiver, Request::Approve(code.clone()));
    let Reply::Approved(tokens) = run(&mut station, Request::Poll(code)) else {
        panic!("expected approval from the new server")
    };
    assert!(vault.read_session().unwrap().is_none());
    assert!(matches!(
        run(&mut station, Request::FinishPairing(tokens)),
        Reply::SignedIn(owner, _) if owner.server.web == family
    ));
    let mut restored = Api::new(vault);
    run(&mut restored, Request::Restore);
    assert_eq!(profile(&mut restored).my_babies[0].id, baby);
}

#[test]
fn sign_in_code_and_link_share_one_session_on_the_selected_server() {
    let temp = TempDir::new().unwrap();
    let (mut app, vault) = client(&temp, "code");
    let email = format!("{}@example.test", Id::new_v4());
    let Reply::SignInEmail(SignInEmail {
        request_id: Some(request_id),
        ..
    }) = run(&mut app, Request::SendLink(email.clone()))
    else {
        panic!("expected an email code");
    };
    drop(app);
    let mut app = Api::new(vault.clone());
    assert!(matches!(
        run(&mut app, Request::Restore),
        Reply::SignInEmail(mail) if mail.request_id == Some(request_id) && mail.email == email
    ));
    let text = mail_text(&email, false);
    let code = text
        .split_whitespace()
        .find(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit()))
        .unwrap()
        .to_owned();
    let link = text
        .split_whitespace()
        .find_map(|part| Url::parse(part).ok().filter(|url| url.has_host()))
        .unwrap();
    assert_eq!(link.origin(), service("BUBSIE_TEST_WEB").origin());
    let token = link.fragment().unwrap().strip_prefix("token=").unwrap();
    let request = Request::VerifyCode { request_id, code };
    assert!(matches!(
        run(&mut app, request.clone()),
        Reply::SignedIn(..)
    ));
    assert_eq!(profile(&mut app).me.email, email);
    assert!(vault.pending_email(&service("BUBSIE_TEST_WEB")).is_none());
    assert_eq!(
        vault.read_session().unwrap().unwrap().tokens.user.email,
        email
    );
    let (mut other, empty) = client(&temp, "other");
    for retry in [request, Request::Verify(token.to_owned())] {
        assert!(matches!(
            pollster::block_on(other.run(&retry)),
            Err(Error::Invalid(_))
        ));
        assert!(empty.read_session().unwrap().is_none());
    }
}

#[test]
fn the_signed_out_server_survives_a_restart_and_supersedes_a_cached_api() {
    let web = local_web("BUBSIE_TEST_WEB");
    let temp = TempDir::new().unwrap();
    let vault = Vault::isolated(temp.path().to_owned());
    let mut app = Api::new(vault.clone());
    if std::env::var_os("BUBSIE_TEST_SECOND_WEB").is_some() {
        let previous = local_web("BUBSIE_TEST_SECOND_WEB");
        run(&mut app, Request::SaveServer(previous.clone()));
        assert!(matches!(run(&mut app, Request::Device), Reply::Device(_, url) if url == previous));
    }
    run(&mut app, Request::SaveServer(web.clone()));
    let email = format!("{}@example.test", Id::new_v4());
    run(&mut app, Request::SendLink(email.clone()));
    drop(app);
    assert!(vault.read_session().unwrap().is_none());

    let mut reopened = Api::new(vault.clone());
    assert!(
        matches!(run(&mut reopened, Request::Restore), Reply::SignInEmail(mail) if mail.web == web && mail.email == email)
    );
    verify(&mut reopened, &email);
    assert_eq!(profile(&mut reopened).me.email, email);
    let change = Request::SaveServer(Url::parse("https://other.example.test").unwrap());
    assert!(matches!(
        pollster::block_on(reopened.run(&change)),
        Err(Error::Invalid(_))
    ));
    run(&mut reopened, Request::SignOut);
    assert!(
        matches!(run(&mut Api::new(vault), Request::Restore), Reply::SignedOut(url) if url == web)
    );
}

#[test]
fn deletion_ends_other_sessions_and_clears_only_the_deleted_caregivers_journal() {
    let temp = TempDir::new().unwrap();
    let (mut phone, vault) = client(&temp, "phone");
    let email = format!("{}@example.test", Id::new_v4());
    run(&mut phone, Request::SendLink(email.clone()));
    verify(&mut phone, &email);
    let session = vault.read_session().unwrap().unwrap();
    let (mut tablet, tablet_vault) = client(&temp, "tablet");
    tablet_vault.save_session(&session).unwrap();
    run(&mut tablet, Request::Restore);
    assert_eq!(profile(&mut tablet).me.email, email);

    let mut local = Local::default();
    let other = Owner {
        user: Id::new_v4(),
        ..session.owner()
    };
    let draft = |text: &str| {
        Change::Create(Event {
            paused: false,
            version: None,
            logged_by_id: None,
            created_at: None,
            id: Id::new_v4(),
            baby_id: Id::new_v4(),
            started_at: Utc::now(),
            ended_at: None,
            details: Details::Note { text: text.into() },
        })
    };
    local.select(other.clone());
    let retained = local.journal.queue(draft("Other caregiver"), Utc::now());
    local.select(session.owner());
    local.journal.set_profile(profile(&mut phone));
    local.journal.queue(draft("My draft"), Utc::now());
    vault.save(&local).unwrap();

    assert!(matches!(
        run(&mut phone, Request::SendDeletionCode),
        Reply::Ok
    ));
    let code = mail_text(&email, true)
        .split(|ch: char| !ch.is_ascii_digit())
        .find(|s| s.len() == 8)
        .unwrap()
        .to_owned();
    let wrong = if code == "00000000" {
        "11111111"
    } else {
        "00000000"
    };
    assert!(matches!(
        pollster::block_on(phone.run(&Request::DeleteAccount(wrong.into()))),
        Err(Error::Refused(_))
    ));
    assert_eq!(profile(&mut phone).me.email, email);
    assert_eq!(vault.read().unwrap().journal.outbox.len(), 1);
    assert!(matches!(
        run(&mut phone, Request::DeleteAccount(code)),
        Reply::AccountDeleted {
            cleanup_failed: false
        }
    ));
    assert!(vault.read_session().unwrap().is_none());
    let mut cleaned = vault.read().unwrap();
    assert!(cleaned.owner.is_none());
    assert!(cleaned.journal.outbox.is_empty());
    assert!(cleaned.journal.profile.is_none());
    cleaned.select(other);
    assert_eq!(cleaned.journal.outbox.len(), 1);
    assert_eq!(cleaned.journal.outbox[0].id, retained);
    assert!(matches!(
        run(&mut Api::new(vault), Request::Restore),
        Reply::SignedOut(_)
    ));
    assert!(matches!(
        pollster::block_on(tablet.run(&Request::Passkeys)),
        Err(Error::Expired)
    ));
    assert!(tablet_vault.read_session().unwrap().is_none());
}

#[test]
fn widget_actions_sync_to_a_second_client_without_replays() {
    let temp = TempDir::new().unwrap();
    let (mut phone, vault) = client(&temp, "widget");
    let email = format!("{}@example.test", Id::new_v4());
    run(&mut phone, Request::SendLink(email.clone()));
    verify(&mut phone, &email);
    run(&mut phone, Request::CreateHousehold);
    let Reply::Baby(baby) = run(
        &mut phone,
        Request::SaveBaby {
            id: None,
            fields: json!({"name":"River","birthDate":"2026-01-17","gender":"female"}),
        },
    ) else {
        panic!()
    };
    let session = vault.read_session().unwrap().unwrap();
    let (mut tablet, other) = client(&temp, "reader");
    other.save_session(&session).unwrap();
    run(&mut tablet, Request::Restore);

    let mut state = crate::app::State::default();
    state.web = session.owner().server.web.clone();
    state.owner = Some(session.owner());
    state.journal.set_profile(profile(&mut phone));
    state.journal.recent.insert(baby.id, vec![]);
    for (action, kind, running) in [
        ("create", Kind::Diaper, false),
        ("create", Kind::Sleep, true),
        ("finish", Kind::Sleep, false),
        ("create", Kind::Feed, true),
    ] {
        state.now = Utc::now();
        let controls = state.controls();
        let command = controls[kind.key()][action].as_str().unwrap();
        assert!(state.control(command));
        state.control(command);
        assert_eq!(state.journal.outbox.len(), 1);
        let pending = state.journal.outbox[0].clone();
        let saved = write(&mut phone, pending.change).unwrap();
        assert_eq!(saved.kind(), kind);
        assert_eq!(saved.running(), running);
        let Reply::Events(events) = run(&mut tablet, Request::Recent(baby.id)) else {
            panic!()
        };
        assert_eq!(events.iter().filter(|e| e.kind() == kind).count(), 1);
        assert!(events.contains(&saved));
        state.journal.acknowledge(pending.id, Some(saved));
        state.journal.recent.insert(baby.id, events);
    }
}

#[test]
#[cfg(feature = "android-voice")]
fn voice_pause_replay_and_history_on_both_server_generations() {
    use crate::{assistant::history::Source, journal::Journal};
    let temp = TempDir::new().unwrap();
    let (mut phone, _) = client(&temp, "voice");
    let email = format!("{}@example.test", Id::new_v4());
    run(&mut phone, Request::SendLink(email.clone()));
    verify(&mut phone, &email);
    run(&mut phone, Request::CreateHousehold);
    let Reply::Baby(baby) = run(
        &mut phone,
        Request::SaveBaby {
            id: None,
            fields: json!({"name":"Robin","birthDate":"2026-01-17"}),
        },
    ) else {
        panic!()
    };
    let account = profile(&mut phone);
    let household = account.my_household.unwrap().id;
    let now = Utc::now();
    let sleep = write(
        &mut phone,
        Change::Create(Event {
            paused: false,
            version: None,
            logged_by_id: None,
            created_at: None,
            id: Id::new_v4(),
            baby_id: baby.id,
            started_at: now - TimeDelta::minutes(25),
            ended_at: None,
            details: Details::inferred(Kind::Sleep, &[]),
        }),
    )
    .unwrap();
    let mut paused = sleep.clone();
    paused.ended_at = Some(now - TimeDelta::minutes(5));
    paused.paused = true;
    let mut finished = paused.clone();
    finished.paused = false;
    let mut journal = Journal::default();
    journal.queue(
        Change::Edit {
            before: sleep,
            after: paused.clone(),
        },
        now,
    );
    journal.queue(
        Change::Edit {
            before: paused,
            after: finished.clone(),
        },
        now,
    );
    let pause = Request::Write(Box::new(journal.outbox[0].clone()), now);
    let clear = Request::Write(Box::new(journal.outbox[1].clone()), now);
    let legacy = std::env::var_os("BUBSIE_TEST_LEGACY_PAUSE").is_some();
    for _ in 0..2 {
        let row = match run(&mut phone, pause.clone()) {
            Reply::LocalPause(row) if legacy => row,
            Reply::Written(Some(row)) if !legacy => row,
            _ => panic!("unexpected pause receipt"),
        };
        assert_eq!(row.paused, !legacy);
        assert_eq!(row.version, Some(2));
        assert_eq!(
            row.ended_at.unwrap().timestamp_millis(),
            finished.ended_at.unwrap().timestamp_millis()
        );
    }
    for _ in 0..2 {
        let Reply::Written(Some(row)) = run(&mut phone, clear.clone()) else {
            panic!("missing resume receipt")
        };
        assert!(!row.active_timer());
        assert_eq!(row.version, Some(3));
    }
    for source in [
        Source::Latest(Kind::Sleep, 64),
        Source::Period(now - TimeDelta::hours(1), now),
    ] {
        let lookup = |baby| Request::VoiceHistory {
            ticket: 1,
            baby,
            user: account.me.id,
            household,
            source,
        };
        let Reply::Events(rows) = run(&mut phone, lookup(baby.id)) else {
            panic!("missing history")
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, finished.id);
        assert_eq!(rows[0].version, Some(3));
        assert!(matches!(
            pollster::block_on(phone.run(&lookup(Id::new_v4()))),
            Err(Error::Unauthorized)
        ));
    }
}

#[test]
fn two_caregivers_pair_a_station_log_and_sync() {
    let temp = TempDir::new().unwrap();
    let (mut first, vault) = client(&temp, "first");
    let email = format!("{}@example.test", Id::new_v4());
    run(&mut first, Request::SendLink(email.clone()));
    assert!(verify(&mut first, &email).is_none());
    assert_eq!(profile(&mut first).me.email, email);
    run(&mut first, Request::CreateHousehold);
    let mut fields =
        json!({"name":"Ari","birthDate":"2026-01-17","gender":"female","birthWeightG":3130});
    let Reply::Baby(baby) = run(
        &mut first,
        Request::SaveBaby {
            id: None,
            fields: fields.clone(),
        },
    ) else {
        panic!()
    };
    fields["id"] = json!(baby.id);
    fields["name"] = json!("Aria");
    run(
        &mut first,
        Request::SaveBaby {
            id: Some(baby.id),
            fields,
        },
    );
    let partner = format!("{}@example.test", Id::new_v4());
    run(&mut first, Request::Invite(partner.clone()));
    let (mut second, _) = client(&temp, "second");
    let code = verify(&mut second, &partner).unwrap();
    run(&mut second, Request::Join(code));
    let shared = profile(&mut second);
    assert_eq!(shared.household_members.len(), 2);
    assert_eq!(shared.my_babies[0].name, "Aria");
    assert_eq!(shared.my_babies[0].birth_weight_g, Some(3130));

    let (mut station, _) = client(&temp, "station");
    let Reply::Device(code, _) = run(&mut station, Request::Device) else {
        panic!()
    };
    assert!(matches!(
        run(&mut station, Request::Poll(code.code.clone())),
        Reply::Pending
    ));
    run(&mut first, Request::Approve(code.code.clone()));
    let Reply::Approved(tokens) = run(&mut station, Request::Poll(code.code)) else {
        panic!("expected station approval")
    };
    assert!(matches!(
        run(&mut station, Request::FinishPairing(tokens)),
        Reply::SignedIn(..)
    ));
    let caregiver = profile(&mut station);
    assert_eq!(caregiver.my_babies[0].id, baby.id);
    if std::env::var_os("BUBSIE_TEST_SECOND_WEB").is_some() {
        transfer_station(&temp, &mut first, baby.id);
    }

    let start = "2026-03-18T10:01:00.123Z".parse().unwrap();
    for kind in Kind::ALL {
        let details = match kind {
            Kind::Feed => Details::Feed {
                feed: Feed::Bottle {
                    amount_ml: Some(73),
                },
                notes: Some("warm".into()),
            },
            Kind::Note => Details::Note {
                text: "First smile".into(),
            },
            _ => Details::inferred(kind, &[]),
        };
        let e = Event {
            paused: false,
            version: None,
            logged_by_id: None,
            created_at: None,
            id: Id::new_v4(),
            baby_id: baby.id,
            started_at: start,
            ended_at: details.instant().then_some(start),
            details,
        };
        let saved = write(&mut station, Change::Create(e.clone())).unwrap();
        let created_at = saved.created_at.expect("server creation time");
        assert_eq!(
            saved,
            Event {
                version: Some(1),
                logged_by_id: Some(caregiver.me.id),
                created_at: Some(created_at),
                ..e.clone()
            }
        );
        assert_eq!(write(&mut station, Change::Create(e)), Some(saved.clone()));
        let e = saved;
        let mut after = e.clone();
        after.version = Some(2);
        after.details.set_notes("Updated");
        if e.running() {
            after.ended_at = Some(start + TimeDelta::minutes(12));
        }
        assert_eq!(
            write(
                &mut second,
                Change::Edit {
                    before: e,
                    after: after.clone()
                }
            ),
            Some(after)
        );
    }
    let Reply::Events(events) = run(
        &mut first,
        Request::Range {
            baby: baby.id,
            start,
            end: start + TimeDelta::hours(1),
        },
    ) else {
        panic!()
    };
    assert_eq!(events.len(), 5);
    assert!(
        events
            .iter()
            .all(|e| e.details.notes() == Some("Updated") && !e.running())
    );
    assert_eq!(events.iter().find_map(|e| e.details.amount()), Some(73));
    for event in events {
        assert!(write(&mut first, Change::Delete(event)).is_none());
    }
    let Reply::Events(events) = run(&mut station, Request::Recent(baby.id)) else {
        panic!()
    };
    assert!(events.is_empty());
    let mut fields = json!({"babyId":baby.id,"measuredAt":"2026-03-19T12:00:00Z","weightG":4832,"lengthMm":564,"headMm":384,"notes":"visit"});
    let Reply::Measurement(m) = run(
        &mut first,
        Request::SaveMeasurement {
            id: None,
            fields: fields.clone(),
        },
    ) else {
        panic!()
    };
    fields["id"] = json!(m.id);
    fields["weightG"] = json!(4880);
    run(
        &mut second,
        Request::SaveMeasurement {
            id: Some(m.id),
            fields,
        },
    );
    let Reply::Growth(points) = run(&mut station, Request::Growth(baby.id)) else {
        panic!()
    };
    assert_eq!(points[0].weight_g, Some(4880));
    run(&mut second, Request::DeleteMeasurement(m.id));
    let Reply::Growth(points) = run(&mut first, Request::Growth(baby.id)) else {
        panic!()
    };
    assert!(points.is_empty());
    assert!(matches!(
        run(
            &mut first,
            Request::StartPasskey {
                register: true,
                email: None
            }
        ),
        Reply::Passkey(_)
    ));
    assert!(matches!(run(&mut first, Request::Passkeys), Reply::Passkeys(keys) if keys.is_empty()));

    let mut revived = Api::new(vault.clone());
    assert!(matches!(
        run(&mut revived, Request::Restore),
        Reply::SignedIn(..)
    ));
    assert_eq!(profile(&mut revived).me.email, email);
    run(&mut revived, Request::SignOut);
    assert!(vault.read_session().unwrap().is_none());
}

#[test]
fn home_widget_taps_reach_the_server_once_and_undo_removes_only_their_entry() {
    let temp = TempDir::new().unwrap();
    let (mut api, _) = client(&temp, "home-widgets");
    let email = format!("{}@example.test", Id::new_v4());
    run(&mut api, Request::SendLink(email.clone()));
    verify(&mut api, &email);
    run(&mut api, Request::CreateHousehold);
    let Reply::Baby(baby) = run(
        &mut api,
        Request::SaveBaby {
            id: None,
            fields: json!({"name":"River","birthDate":"2026-01-17","gender":"female"}),
        },
    ) else {
        panic!()
    };
    let Reply::SignedIn(owner, _) = run(&mut api, Request::Restore) else {
        panic!()
    };
    let mut state = crate::app::State::default();
    state.web = owner.server.web.clone();
    state.owner = Some(owner);
    state.journal.set_profile(profile(&mut api));
    state.journal.recent.insert(baby.id, vec![]);
    let mut sync = |state: &mut crate::app::State| {
        while let Some(pending) = state.journal.outbox.first().cloned() {
            let request = Request::Write(Box::new(pending.clone()), Utc::now());
            let Reply::Written(saved) = run(&mut api, request) else {
                panic!("unsaved tap")
            };
            state.journal.acknowledge(pending.id, saved);
        }
        let Reply::Events(events) = run(&mut api, Request::Recent(baby.id)) else {
            panic!()
        };
        events
    };
    let tap = |state: &crate::app::State, index: usize, command: &str, id: Id| {
        let widget = serde_json::to_value(state.widget().unwrap()).unwrap();
        let command = widget["home"]["actions"][index][command].as_str().unwrap();
        let at = state.now.timestamp_millis();
        format!(
            "{}?at={at}&id={id}",
            command.replace("{id}", &id.to_string())
        )
    };
    state.now = Utc::now() - TimeDelta::seconds(30);
    let (kept, undone, nap) = (Id::new_v4(), Id::new_v4(), Id::new_v4());
    let first = tap(&state, 2, "start", kept);
    assert!(state.control(&first));
    assert!(state.control(&first));
    assert_eq!(sync(&mut state).len(), 1);
    state.now += TimeDelta::seconds(11);
    let second = tap(&state, 2, "start", undone);
    let undo = tap(&state, 2, "undo", undone);
    assert!(state.control(&second));
    assert_eq!(sync(&mut state).len(), 2);
    assert!(!state.control(&tap(&state, 2, "undo", kept)));
    assert!(state.control(&undo));
    assert_eq!(sync(&mut state).len(), 1);
    assert!(!state.control(&second));
    assert_eq!(sync(&mut state).len(), 1);
    let early = Id::new_v4();
    let third = tap(&state, 2, "start", early);
    assert!(state.control(&tap(&state, 2, "undo", early)));
    state.now += TimeDelta::seconds(3);
    assert!(!state.control(&third));
    assert_eq!(sync(&mut state).len(), 1);
    let start = tap(&state, 1, "start", nap);
    let end = (state.now + TimeDelta::seconds(5)).timestamp_millis();
    state.now += TimeDelta::seconds(12);
    assert!(state.control(&format!("{start}&end={end}")));
    assert!(state.control(&start));
    let events = sync(&mut state);
    let ids: Vec<_> = events.iter().map(|e| e.id).collect();
    assert_eq!(ids, [nap, kept]);
    let length = events[0].ended_at.unwrap() - events[0].started_at;
    assert_eq!(length, TimeDelta::seconds(5));
}

#[test]
fn android_controls_sync_segments_and_tiles_to_the_selected_server() {
    let temp = TempDir::new().unwrap();
    let (mut api, _) = client(&temp, "controls");
    let email = format!("{}@example.test", Id::new_v4());
    run(&mut api, Request::SendLink(email.clone()));
    verify(&mut api, &email);
    run(&mut api, Request::CreateHousehold);
    let Reply::Baby(baby) = run(
        &mut api,
        Request::SaveBaby {
            id: None,
            fields: json!({"name":"River","birthDate":"2026-01-17","gender":"female"}),
        },
    ) else {
        panic!()
    };
    let Reply::SignedIn(owner, _) = run(&mut api, Request::Restore) else {
        panic!()
    };
    let mut state = crate::app::State::default();
    state.web = owner.server.web.clone();
    state.owner = Some(owner);
    state.journal.set_profile(profile(&mut api));
    state.now = Utc::now() - TimeDelta::minutes(15);
    let pump = write(
        &mut api,
        Change::Create(Event {
            paused: false,
            version: None,
            logged_by_id: None,
            created_at: None,
            id: Id::new_v4(),
            baby_id: baby.id,
            started_at: state.now - TimeDelta::minutes(1),
            ended_at: None,
            details: Details::inferred(Kind::Pump, &[]),
        }),
    )
    .unwrap();
    state.journal.recent.insert(baby.id, vec![pump]);
    for (kind, action) in [
        ("sleep", "create"),
        ("sleep", "finish"),
        ("feed", "create"),
        ("feed", "switch"),
        ("feed", "toggle"),
        ("feed", "toggle"),
        ("feed", "finish"),
        ("diaper", "create"),
        ("pump", "switch"),
        ("pump", "toggle"),
        ("pump", "toggle"),
        ("pump", "finish"),
    ] {
        let command = state.controls()[kind][action].as_str().unwrap().to_owned();
        assert!(state.control(&command));
        assert!(!state.control(&command));
        while let Some(pending) = state.journal.outbox.first().cloned() {
            let Reply::Written(saved) = run(
                &mut api,
                Request::Write(Box::new(pending.clone()), Utc::now()),
            ) else {
                panic!("unsaved command")
            };
            state.journal.acknowledge(pending.id, saved);
        }
        state.now += TimeDelta::minutes(1);
    }
    let Reply::Events(events) = run(&mut api, Request::Recent(baby.id)) else {
        panic!()
    };
    assert_eq!(events.len(), 8);
    assert_eq!(events.iter().filter(|e| e.kind() == Kind::Pump).count(), 3);
    assert!(events.iter().all(|e| !e.running() && e.baby_id == baby.id));
    assert_eq!(events.iter().filter(|e| e.kind() == Kind::Feed).count(), 3);
}
