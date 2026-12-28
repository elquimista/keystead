//! Two CLI profiles, Alice and Bob, against a real server over HTTP on a local port.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use keystead_cli::commands::{self, EditOutcome, Role};
use keystead_client::profile;
use keystead_core::ids::UserId;
use keystead_core::items::{Details, Overview};
use keystead_server::AppState;

struct Fixture {
    _runtime: tokio::runtime::Runtime,
    url: String,
    setup_code: String,
    root: PathBuf,
    /// What happens to the next request to start a change of the owner's kit.
    trouble: Arc<Mutex<Option<Trouble>>>,
}

/// How the connection to the server fails.
#[derive(Clone, Copy, PartialEq)]
enum Trouble {
    /// The request never gets there, once.
    RequestLost,
    /// The server does it, and its answer is lost, once.
    AnswerLost,
    /// The same, and nothing gets through afterwards.
    AnswerLostThenDown,
    Down,
}

async fn troubled(
    axum::extract::State(trouble): axum::extract::State<Arc<Mutex<Option<Trouble>>>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let starts = request.uri().path() == "/v1/owner/key-change";
    let now = *trouble.lock().unwrap();
    let then = match now {
        Some(Trouble::Down) => return StatusCode::BAD_GATEWAY.into_response(),
        Some(Trouble::RequestLost) if starts => {
            *trouble.lock().unwrap() = None;
            return StatusCode::BAD_GATEWAY.into_response();
        }
        Some(Trouble::AnswerLost) if starts => None,
        Some(Trouble::AnswerLostThenDown) if starts => Some(Trouble::Down),
        _ => return next.run(request).await,
    };
    next.run(request).await;
    *trouble.lock().unwrap() = then;
    StatusCode::GATEWAY_TIMEOUT.into_response()
}

impl Fixture {
    fn start() -> Self {
        // Throwaway accounts stay out of the login Keychain.
        keystead_cli::device::keep_keys_in_files();
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "keystead-cli-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();

        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (state, setup_code, listener) = runtime.block_on(async {
            // The owner's change of their kit waits no time here.
            let state = AppState::open(&root.join("server.sqlite"))
                .await
                .unwrap()
                .with_owner_change_wait(0);
            let code = state.pending_setup_code().await.unwrap().unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            (state, code, listener)
        });
        let url = format!("http://{}", listener.local_addr().unwrap());
        let trouble = Arc::new(Mutex::new(None));
        let router = keystead_server::router(state).layer(axum::middleware::from_fn_with_state(
            trouble.clone(),
            troubled,
        ));
        runtime.spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        Self {
            _runtime: runtime,
            url,
            setup_code,
            root,
            trouble,
        }
    }

    fn home(&self, who: &str) -> PathBuf {
        self.root.join(who)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn login(name: &str, password: &str) -> (Overview, Details) {
    (
        Overview {
            name: name.into(),
            username: "root@example.com".into(),
            ..Overview::default()
        },
        Details {
            password: password.into(),
            notes: String::new(),
            otp: String::new(),
            fields: Vec::new(),
        },
    )
}

fn show_password(home: &Path, name: &str) -> String {
    commands::show(home, name, None).unwrap().1.password.clone()
}

/// Starting a change of the kit while the connection fails: the new words are shown if it
/// started, whether at once or the next time, and never thrown away while that isn't known.
#[test]
fn a_change_of_a_kit_survives_a_lost_answer() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let first = commands::recovery_kit(&alice).unwrap().0;
    let trouble = |trouble| *fixture.trouble.lock().unwrap() = trouble;

    // It never got there: nothing changed, and it isn't said again later.
    trouble(Some(Trouble::RequestLost));
    let error = commands::change_kit(&alice).err().unwrap().to_string();
    assert!(error.contains("didn't start"), "{error}");
    assert!(commands::sync(&alice).unwrap().kit_change_ended.is_none());
    assert_eq!(commands::recovery_kit(&alice).unwrap().0, first);

    // Only the answer was lost, and the sync afterwards tells: with no wait here, it's done.
    trouble(Some(Trouble::AnswerLost));
    let second = commands::change_kit(&alice).unwrap().words.unwrap();
    assert_eq!(commands::recovery_kit(&alice).unwrap().0, second);

    // The server stays away: the new kit is kept, and is the account's once it's back.
    trouble(Some(Trouble::AnswerLostThenDown));
    let error = commands::change_kit(&alice).err().unwrap().to_string();
    assert!(error.contains("may have started all the same"), "{error}");
    assert_eq!(commands::recovery_kit(&alice).unwrap().0, second);
    trouble(None);
    assert!(commands::sync(&alice).unwrap().kit_change_ended.is_none());
    let third = commands::recovery_kit(&alice).unwrap().0;
    assert_ne!(third, second);
    commands::recover(&fixture.home("phone"), &fixture.url, None, &third).unwrap();
}

#[test]
fn custom_fields_are_set_shown_and_removed() {
    use keystead_core::items::CustomField;
    let field = |name: &str, value: &str| CustomField {
        name: name.into(),
        value: value.into(),
    };
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let (overview, mut details) = login("Bank", "bank-pw");
    details.fields = vec![field("PIN", "4321")];
    commands::add(&alice, None, overview, details).unwrap();

    // `edit --field pin` gives PIN a new value, in any case; a new name is added.
    commands::update(
        &alice,
        "Bank",
        None,
        commands::Changes {
            set_fields: vec![field("pin", "1234"), field("Card", "4111")],
            ..commands::Changes::default()
        },
    )
    .unwrap();
    let (overview, details) = commands::show(&alice, "Bank", None).unwrap();
    assert_eq!(
        details.fields,
        vec![field("PIN", "1234"), field("Card", "4111")]
    );
    assert_eq!(
        commands::custom_field(&overview, &details, "card").unwrap(),
        "4111"
    );
    assert_eq!(details.password, "bank-pw", "other fields stay");

    // `--remove-field`; one that isn't there is an error, and nothing is saved.
    let missing = commands::update(
        &alice,
        "Bank",
        None,
        commands::Changes {
            remove_fields: vec!["Card".into(), "Nope".into()],
            ..commands::Changes::default()
        },
    );
    assert!(missing.is_err());
    commands::update(
        &alice,
        "Bank",
        None,
        commands::Changes {
            remove_fields: vec!["Card".into()],
            ..commands::Changes::default()
        },
    )
    .unwrap();
    let (overview, details) = commands::show(&alice, "Bank", None).unwrap();
    assert_eq!(details.fields, vec![field("PIN", "1234")]);
    assert!(commands::custom_field(&overview, &details, "Card").is_err());

    // One shown rather than hidden, set in an app: read, set and removed as the hidden ones
    // are, and setting it keeps it shown, in its place.
    let (mut overview, mut details) = login("Telecom", "telecom-pw");
    (details.fields, overview.shown_fields) = keystead_core::items::split_fields([
        (field("Account", "55-1234"), false),
        (field("PIN", "9999"), true),
    ]);
    commands::add(&alice, None, overview, details).unwrap();
    let (overview, details) = commands::show(&alice, "Telecom", None).unwrap();
    assert_eq!(overview.field_names(), ["Account", "PIN"]);
    assert_eq!(
        commands::custom_field(&overview, &details, "account").unwrap(),
        "55-1234"
    );
    commands::update(
        &alice,
        "Telecom",
        None,
        commands::Changes {
            set_fields: vec![field("account", "55-9876")],
            ..commands::Changes::default()
        },
    )
    .unwrap();
    let (overview, details) = commands::show(&alice, "Telecom", None).unwrap();
    assert_eq!(overview.field_names(), ["Account", "PIN"]);
    assert_eq!(overview.shown_fields[0].value, "55-9876");
    assert_eq!(details.fields, vec![field("PIN", "9999")]);
    commands::update(
        &alice,
        "Telecom",
        None,
        commands::Changes {
            remove_fields: vec!["Account".into()],
            ..commands::Changes::default()
        },
    )
    .unwrap();
    let (overview, _) = commands::show(&alice, "Telecom", None).unwrap();
    assert_eq!(overview.field_names(), ["PIN"]);

    // `edit --description` sets it, and an empty one removes it.
    for description in ["Company account", ""] {
        commands::update(
            &alice,
            "Bank",
            None,
            commands::Changes {
                description: Some(description.into()),
                ..commands::Changes::default()
            },
        )
        .unwrap();
        let (overview, _) = commands::show(&alice, "Bank", None).unwrap();
        assert_eq!(overview.description, description);
    }
}

#[test]
fn rm_deletes_several_logins_and_none_if_one_isnt_found() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    for name in ["Bank", "Mail", "VPN"] {
        let (overview, details) = login(name, "pw");
        commands::add(&alice, None, overview, details).unwrap();
    }
    let names = |list: &[&str]| {
        list.iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
    };

    assert!(commands::remove_many(&alice, &names(&["Bank", "Nope"]), None).is_err());
    assert_eq!(commands::list(&alice).unwrap().len(), 3, "nothing deleted");

    let summary = commands::remove_many(&alice, &names(&["Bank", "Mail"]), None).unwrap();
    assert_eq!((summary.deleted, summary.view_only), (2, 0));
    let left: Vec<String> = commands::list(&alice)
        .unwrap()
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(left, ["VPN"]);
}

#[test]
fn alice_and_bob_share_a_password() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    let bob = fixture.home("bob");

    let owner = commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    assert_eq!(owner.user_id, UserId(1));

    let invite = commands::invite(&alice, "Bob").unwrap();
    let me = commands::join(
        &bob,
        &invite.server,
        &invite.token,
        &invite.owner_fingerprint,
        None,
    )
    .unwrap();
    assert_eq!(me.name, "Bob");

    // Until Alice approves Bob, she can't share with him.
    commands::create_folder(&alice, "Production").unwrap();
    assert!(commands::share_folder(&alice, "Production", me.user_id, Role::Edit).is_err());

    // A wrong fingerprint is refused; the one Bob reads out works.
    assert!(commands::approve(&alice, me.user_id, "0000-0000-0000-0000-0000").is_err());
    commands::approve(&alice, me.user_id, &me.fingerprint).unwrap();
    let users = commands::users(&bob).unwrap();
    assert!(users.iter().all(|user| user.approved));

    commands::share_folder(&alice, "Production", me.user_id, Role::Edit).unwrap();
    let (overview, details) = login("AWS root", "first-secret");
    commands::add(&alice, Some("Production"), overview, details).unwrap();

    // Bob sees it after syncing.
    let rows = commands::list(&bob).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].folder.as_deref(), Some("Production"));
    assert_eq!(rows[0].name, "AWS root");
    assert_eq!(show_password(&bob, "AWS root"), "first-secret");

    // Bob changes it; Alice sees his version.
    let outcome = commands::edit(&bob, "AWS root", None, "bobs-secret").unwrap();
    assert!(matches!(outcome, EditOutcome::Saved { version: 2 }));
    assert_eq!(show_password(&alice, "AWS root"), "bobs-secret");

    // A login of Alice's own reaches Bob only once she shares it.
    let (overview, details) = login("Bank", "own-secret");
    commands::add(&alice, None, overview, details).unwrap();
    assert_eq!(commands::list(&bob).unwrap().len(), 1);
    assert_eq!(
        commands::share(&alice, "Bank", None, me.user_id, Role::Edit).unwrap(),
        "Bob"
    );
    let rows = commands::list(&bob).unwrap();
    let bank = rows.iter().find(|row| row.name == "Bank").unwrap();
    assert_eq!(bank.folder, None);
    assert_eq!(bank.owner.as_deref(), Some("Alice"));
    assert_eq!(show_password(&bob, "Bank"), "own-secret");

    // Several at once: Bank he already has stays as it is.
    for name in ["Mail", "VPN"] {
        let (overview, details) = login(name, "more-secret");
        commands::add(&alice, None, overview, details).unwrap();
    }
    let names = ["Bank", "Mail", "VPN"].map(String::from);
    let (who, summary) = commands::share_many(
        &alice,
        &names,
        None,
        commands::ShareWith::User(me.user_id),
        Role::View,
    )
    .unwrap();
    assert_eq!(who, "Bob");
    assert_eq!((summary.shared, summary.already), (2, 1));
    assert_eq!(show_password(&bob, "VPN"), "more-secret");

    // Bob edits a few fields; the password stays unless asked for.
    commands::update(
        &bob,
        "Bank",
        None,
        commands::Changes {
            username: Some("bob@example.com".into()),
            notes: Some("Branch 12".into()),
            ..commands::Changes::default()
        },
    )
    .unwrap();
    let (overview, details) = commands::show(&alice, "Bank", None).unwrap();
    assert_eq!(overview.username, "bob@example.com");
    assert_eq!(details.notes, "Branch 12");
    assert_eq!(details.password, "own-secret");

    // Alice deletes it; it's gone for Bob too.
    commands::remove(&alice, "Bank", None).unwrap();
    assert!(
        commands::list(&bob)
            .unwrap()
            .iter()
            .all(|row| row.name != "Bank")
    );
    assert!(commands::show(&bob, "Bank", None).is_err());
}

#[test]
fn the_owner_lists_invites_and_takes_one_back() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    assert_eq!(commands::pending_invites(&alice).unwrap(), Some(Vec::new()));

    let for_bob = commands::invite(&alice, "Bob").unwrap();
    let for_carol = commands::invite(&alice, "Carol").unwrap();
    let waiting = commands::pending_invites(&alice).unwrap().unwrap();
    let names: Vec<&str> = waiting.iter().map(|invite| invite.name.as_str()).collect();
    assert_eq!(names, ["Bob", "Carol"]);
    // An invite works for seven days, and its line says until when.
    assert_eq!(waiting[0].expires_at - waiting[0].created_at, 7 * 86_400);
    assert_eq!(for_bob.expires_at, Some(waiting[0].expires_at));

    // Bob's invite is taken back: his line stops working, and Carol's still does.
    commands::revoke_invite(&alice, waiting[0].id).unwrap();
    let error = commands::join(
        &fixture.home("bob"),
        &for_bob.server,
        &for_bob.token,
        &for_bob.owner_fingerprint,
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("revoked"), "{error}");
    assert!(!fixture.home("bob").join("profile.json").exists());
    let carol = fixture.home("carol");
    commands::join(
        &carol,
        &for_carol.server,
        &for_carol.token,
        &for_carol.owner_fingerprint,
        None,
    )
    .unwrap();
    assert_eq!(commands::pending_invites(&alice).unwrap(), Some(Vec::new()));

    // Neither can be taken back now, and only the owner sees or takes back invites.
    for invite in &waiting {
        let error = commands::revoke_invite(&alice, invite.id).unwrap_err();
        assert!(error.to_string().contains("isn't waiting"), "{error}");
    }
    assert!(commands::pending_invites(&carol).is_err());
    assert!(commands::revoke_invite(&carol, waiting[0].id).is_err());
}

#[test]
fn joining_checks_the_owner_fingerprint() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let invite = commands::invite(&alice, "Bob").unwrap();

    let error = commands::join(
        &fixture.home("bob"),
        &invite.server,
        &invite.token,
        "0000-0000-0000-0000-0000",
        None,
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("Don't trust this server"),
        "{error}"
    );
    assert!(!fixture.home("bob").join("profile.json").exists());
    assert!(!fixture.home("bob").join("device.json").exists());
}

#[test]
fn members_and_the_owner_change_their_recovery_kits() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    let bob = fixture.home("bob");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let invite = commands::invite(&alice, "Bob").unwrap();
    let me = commands::join(
        &bob,
        &invite.server,
        &invite.token,
        &invite.owner_fingerprint,
        None,
    )
    .unwrap();
    commands::approve(&alice, me.user_id, &me.fingerprint).unwrap();
    commands::create_folder(&alice, "Production").unwrap();
    commands::share_folder(&alice, "Production", me.user_id, Role::Edit).unwrap();
    let (overview, details) = login("AWS root", "s3cret");
    commands::add(&alice, Some("Production"), overview, details).unwrap();
    let (old_words, _) = commands::recovery_kit(&bob).unwrap();

    // Bob changes his kit; the owner approves the fingerprint he reads out.
    let shown = commands::change_kit(&bob).unwrap();
    let state = shown.state.unwrap();
    assert!(state.here && !state.owner);
    let new_words = shown.words.unwrap();
    assert_ne!(new_words, old_words);
    // Asking again shows the same change, not a new one.
    assert_eq!(
        commands::change_kit(&bob).unwrap().words.unwrap(),
        new_words
    );
    let users = commands::users(&alice).unwrap();
    assert!(
        users
            .iter()
            .any(|user| user.user_id == me.user_id && user.kit_change)
    );
    commands::approve_recovery(&alice, me.user_id, &state.fingerprint).unwrap();
    let report = commands::sync(&bob).unwrap();
    assert!(report.summary.kit_changed);
    assert_eq!(commands::recovery_kit(&bob).unwrap().0, new_words);
    assert_eq!(show_password(&bob, "AWS root"), "s3cret");
    // The old words open nothing; the new ones do.
    let owner = commands::whoami(&alice).unwrap().fingerprint;
    assert!(
        commands::recover(&fixture.home("old"), &fixture.url, Some(&owner), &old_words).is_err()
    );
    commands::recover(
        &fixture.home("bob-2"),
        &fixture.url,
        Some(&owner),
        &new_words,
    )
    .unwrap();

    // Signing out of the machine that started a change ends it: said there first, as the
    // last sync knew it, and on the other one, once.
    let bob_2 = fixture.home("bob-2");
    let shown = commands::change_kit(&bob_2).unwrap();
    assert!(commands::waiting_kit_change(&bob_2).unwrap().unwrap().here);
    commands::sync(&bob).unwrap();
    assert!(!commands::waiting_kit_change(&bob).unwrap().unwrap().here);
    commands::sign_out(&bob_2).unwrap();
    let ended = commands::sync(&bob).unwrap().kit_change_ended.unwrap();
    let text = commands::kit_change_ended_text(&ended);
    assert!(text.contains("was signed out or removed"), "{text}");
    // A change that ran out of time says whose fault that was.
    let lapsed = |owner| {
        let why = profile::KitChangeEnd::Lapsed;
        commands::kit_change_ended_text(&profile::KitChangeEnded {
            owner,
            why,
            ..ended.clone()
        })
    };
    assert!(lapsed(false).contains("didn't approve it in time"));
    assert!(lapsed(true).contains("in the week after it was due"));
    assert!(commands::sync(&bob).unwrap().kit_change_ended.is_none());
    assert!(commands::waiting_kit_change(&bob).unwrap().is_none());
    let refused = commands::recover(&bob_2, &fixture.url, Some(&owner), &shown.words.unwrap());
    assert!(refused.is_err());

    // The owner changes theirs; with no wait here, the next sync finishes it.
    let (alice_old, _) = commands::recovery_kit(&alice).unwrap();
    let shown = commands::change_kit(&alice).unwrap();
    assert!(shown.state.is_none_or(|state| state.owner));
    commands::sync(&alice).unwrap();
    let alice_new = commands::recovery_kit(&alice).unwrap();
    assert_ne!(alice_new.0, alice_old);
    assert_eq!(alice_new.0, shown.words.unwrap());
    // Bob follows, and is told once.
    let report = commands::sync(&bob).unwrap();
    assert_eq!(
        report.owner_changed.as_deref(),
        Some(alice_new.1.fingerprint.as_str())
    );
    assert!(commands::sync(&bob).unwrap().owner_changed.is_none());
    assert_eq!(show_password(&bob, "AWS root"), "s3cret");
    // A line made with the owner's old fingerprint still works.
    commands::recover(
        &fixture.home("bob-3"),
        &fixture.url,
        Some(&owner),
        &new_words,
    )
    .unwrap();
    assert!(commands::recover(&fixture.home("alice-old"), &fixture.url, None, &alice_old).is_err());
}

#[test]
fn a_recovery_kit_restores_an_account_on_another_machine() {
    let fixture = Fixture::start();
    let old = fixture.home("alice-old");
    commands::setup(&old, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    commands::create_folder(&old, "Production").unwrap();
    let (overview, details) = login("AWS root", "s3cret");
    commands::add(&old, Some("Production"), overview, details).unwrap();

    let (words, me) = commands::recovery_kit(&old).unwrap();
    assert_eq!(words.split(' ').count(), 24);

    // Typed in from paper, one word per line.
    let typed = words.replace(' ', "\n");
    let new = fixture.home("alice-new");
    // The owner can leave out the owner's fingerprint: it's their own.
    let recovered = commands::recover(&new, &fixture.url, None, &typed).unwrap();
    assert_eq!(recovered.fingerprint, me.fingerprint);
    assert!(recovered.is_owner);
    assert_eq!(show_password(&new, "AWS root"), "s3cret");

    let devices = commands::devices(&new).unwrap();
    assert_eq!(devices.len(), 2);
    let old_device = devices.iter().find(|device| !device.current).unwrap();
    let renamed = commands::rename_device(&new, old_device.id, "Lost  Mac").unwrap();
    assert_eq!(renamed, "Lost Mac");
    assert!(
        commands::devices(&old)
            .unwrap()
            .iter()
            .any(|device| device.current && device.name == "Lost Mac")
    );
    commands::remove_device(&new, old_device.id).unwrap();
    assert!(
        commands::sync(&old).is_err(),
        "the removed device is locked out"
    );

    // Signing out forgets this machine, here and on the server.
    assert_eq!(commands::sign_out(&new).unwrap(), None);
    assert!(!new.join("profile.json").exists());
    assert!(!new.join("device.json").exists());
    assert!(commands::whoami(&new).is_err());
    let again = fixture.home("alice-again");
    commands::recover(&again, &fixture.url, Some(&me.owner_fingerprint), &words).unwrap();
    assert_eq!(commands::devices(&again).unwrap().len(), 1);
}

#[test]
fn with_the_invites_key_the_owners_next_sync_approves_them() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    let bob = fixture.home("bob");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let invite = commands::invite(&alice, "Bob").unwrap();
    let me = commands::join(
        &bob,
        &invite.server,
        &invite.token,
        &invite.owner_fingerprint,
        invite.key.as_deref(),
    )
    .unwrap();
    // Listing people fetches them, and approves whoever proved their keys.
    let users = commands::users(&alice).unwrap();
    let bob_row = users
        .iter()
        .find(|user| user.user_id == me.user_id)
        .unwrap();
    assert!(bob_row.approved);
    commands::create_folder(&alice, "Production").unwrap();
    commands::share_folder(&alice, "Production", me.user_id, Role::View).unwrap();
}

#[test]
fn health_ignore_hides_what_is_found_now_until_unignored() {
    use commands::{HealthProblem, SettingsSaved};

    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let (overview, details) = login("Emulator PIN", "482913");
    commands::add(&alice, None, overview, details).unwrap();

    let ignored = |home: &Path| -> Vec<(String, Vec<HealthProblem>)> {
        commands::health(home)
            .unwrap()
            .rows
            .into_iter()
            .map(|row| (row.name, row.ignored))
            .collect()
    };
    assert_eq!(ignored(&alice), [("Emulator PIN".to_owned(), vec![])]);
    assert_eq!(
        commands::ignore_health(&alice, "Emulator PIN", None).unwrap(),
        (vec![HealthProblem::Weak], SettingsSaved::Everywhere)
    );
    assert_eq!(
        ignored(&alice),
        [("Emulator PIN".to_owned(), vec![HealthProblem::Weak])]
    );
    // Nothing more to ignore.
    assert!(
        commands::ignore_health(&alice, "Emulator PIN", None)
            .unwrap()
            .0
            .is_empty()
    );
    assert_eq!(
        commands::stop_ignoring_health(&alice, "Emulator PIN", None)
            .unwrap()
            .0,
        [HealthProblem::Weak]
    );
    assert_eq!(ignored(&alice), [("Emulator PIN".to_owned(), vec![])]);
    assert!(
        commands::stop_ignoring_health(&alice, "Emulator PIN", None)
            .unwrap()
            .0
            .is_empty()
    );
}

#[test]
fn a_logins_password_can_have_a_name_of_its_own() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let (mut overview, details) = login("Backup disk", "correct horse battery");
    overview.password_label = "Passphrase".into();
    commands::add(&alice, None, overview, details).unwrap();
    let (overview, details) = commands::show(&alice, "Backup disk", None).unwrap();
    assert_eq!(overview.password_name(), "Passphrase");
    assert_eq!(details.password, "correct horse battery");

    // Empty, it's "Password" again; other fields stay.
    commands::update(
        &alice,
        "Backup disk",
        None,
        commands::Changes {
            password_label: Some(String::new()),
            ..commands::Changes::default()
        },
    )
    .unwrap();
    let (overview, details) = commands::show(&alice, "Backup disk", None).unwrap();
    assert_eq!(overview.password_name(), "Password");
    assert_eq!(details.password, "correct horse battery");
    let history = commands::history(&alice, "Backup disk", None).unwrap();
    assert_eq!(history[0].changes, ["password's name"]);
}

#[test]
fn a_logins_tile_can_have_a_colour_and_an_icon() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let (mut overview, details) = login("Production DB", "pw");
    overview.tile_color = commands::tile_color("Indigo").unwrap();
    overview.tile_icon = commands::tile_icon("database").unwrap();
    commands::add(&alice, None, overview, details).unwrap();
    let (overview, _) = commands::show(&alice, "Production DB", None).unwrap();
    assert_eq!(
        (overview.tile_color.as_str(), overview.tile_icon.as_str()),
        ("indigo", "symbol:database")
    );
    // An emoji, given as it is; a name there isn't is refused.
    assert_eq!(commands::tile_icon("🛰️").unwrap(), "emoji:🛰️");
    assert!(commands::tile_icon("rocketship").is_err());
    assert!(commands::tile_color("chartreuse").is_err());

    // Empty, it's the letter on the automatic colour again; History says the icon changed.
    commands::update(
        &alice,
        "Production DB",
        None,
        commands::Changes {
            tile_color: Some(String::new()),
            tile_icon: Some(String::new()),
            ..commands::Changes::default()
        },
    )
    .unwrap();
    let (overview, _) = commands::show(&alice, "Production DB", None).unwrap();
    assert!(overview.tile_color.is_empty() && overview.tile_icon.is_empty());
    let history = commands::history(&alice, "Production DB", None).unwrap();
    assert_eq!(history[0].changes, ["icon"]);
}

#[test]
fn a_login_can_sign_in_with_another_account() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let (mut overview, details) = login("Ops Google account", "g00gle");
    overview.username = "ops@example.com".into();
    commands::add(&alice, None, overview, details).unwrap();

    // `--sign-in Google` keeps Keystead's own name for it; another stays as typed.
    assert_eq!(commands::sign_in_with("Google"), "google");
    assert_eq!(commands::sign_in_with("EMAIL"), "email");
    assert_eq!(commands::sign_in_with("Okta"), "other:Okta");
    assert_eq!(commands::sign_in_with(" "), "");

    let (mut overview, details) = login("Design tool", "");
    overview.username = "ops@example.com".into();
    overview.sign_in = Some(keystead_core::items::SignIn {
        with: "google".into(),
        login: Some(commands::find_login(&alice, "Ops Google account").unwrap()),
        ..Default::default()
    });
    commands::add(&alice, None, overview, details).unwrap();
    let (overview, details) = commands::show(&alice, "Design tool", None).unwrap();
    assert!(details.password.is_empty());
    assert_eq!(
        commands::signs_in(&alice, &overview).unwrap().as_deref(),
        Some("signs in with Google as ops@example.com, through Ops Google account")
    );

    // An emailed code, unlinked; then a password again.
    let changes = commands::Changes {
        sign_in: Some("email".into()),
        sign_in_login: Some(String::new()),
        ..Default::default()
    };
    commands::update(&alice, "Design tool", None, changes).unwrap();
    let (overview, _) = commands::show(&alice, "Design tool", None).unwrap();
    assert_eq!(
        commands::signs_in(&alice, &overview).unwrap().as_deref(),
        Some("signs in with a code or link sent to ops@example.com")
    );
    let changes = commands::Changes {
        sign_in: Some(String::new()),
        password: Some("pa55".into()),
        ..Default::default()
    };
    commands::update(&alice, "Design tool", None, changes).unwrap();
    let (overview, details) = commands::show(&alice, "Design tool", None).unwrap();
    assert_eq!(overview.sign_in, None);
    assert_eq!(details.password, "pa55");
    // Linking needs a way to sign in.
    let changes = commands::Changes {
        sign_in_login: Some("Ops Google account".into()),
        ..Default::default()
    };
    assert!(commands::update(&alice, "Design tool", None, changes).is_err());
}

#[test]
fn a_login_can_be_archived_and_brought_back() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    let (overview, details) = login("Old CRM", "crm-pass");
    commands::add(&alice, None, overview, details).unwrap();
    commands::archive(&alice, "Old CRM", None, "Account closed").unwrap();
    let row = commands::list(&alice)
        .unwrap()
        .into_iter()
        .find(|row| row.name == "Old CRM")
        .unwrap();
    assert!(row.archived_at.is_some());
    assert_eq!(row.archive_reason, "Account closed");
    // Its password is kept, for the record.
    assert_eq!(show_password(&alice, "Old CRM"), "crm-pass");
    commands::unarchive(&alice, "Old CRM", None).unwrap();
    assert!(
        commands::list(&alice)
            .unwrap()
            .iter()
            .all(|row| row.archived_at.is_none())
    );
}

#[test]
fn a_folder_can_be_archived_and_brought_back() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    commands::create_folder(&alice, "Agency").unwrap();
    commands::create_folder(&alice, "Production").unwrap();
    for (folder, name) in [
        ("Agency", "Slack"),
        ("Agency", "Figma"),
        ("Production", "Wiki"),
    ] {
        let (overview, details) = login(name, "pw");
        commands::add(&alice, Some(folder), overview, details).unwrap();
    }
    let summary = commands::archive_folder(&alice, "Agency", "Contract ended").unwrap();
    assert_eq!(summary.changed, 2);
    assert_eq!(
        commands::folders_archived(&alice).unwrap(),
        [
            ("Agency".to_owned(), true),
            ("Production".to_owned(), false)
        ]
    );
    let summary = commands::unarchive_folder(&alice, "Agency").unwrap();
    assert_eq!(summary.changed, 2);
    assert!(
        commands::folders_archived(&alice)
            .unwrap()
            .iter()
            .all(|(_, archived)| !archived)
    );
}

#[test]
fn a_login_can_be_related_to_others() {
    let fixture = Fixture::start();
    let alice = fixture.home("alice");
    commands::setup(&alice, &fixture.url, &fixture.setup_code, "Alice").unwrap();
    for name in ["VoIP line", "Recovery mail"] {
        let (overview, details) = login(name, "pw");
        commands::add(&alice, None, overview, details).unwrap();
    }
    // Added with one, as `add --related "VoIP line=Phone number"` does.
    let (mut overview, details) = login("Bank", "bank-pass");
    overview.related =
        commands::related_logins(&alice, &["VoIP line = Phone number".to_owned()]).unwrap();
    commands::add(&alice, None, overview, details).unwrap();
    let (overview, _) = commands::show(&alice, "Bank", None).unwrap();
    assert_eq!(
        commands::related_lines(&alice, &overview).unwrap(),
        ["VoIP line (Phone number)"]
    );
    assert_eq!(
        commands::linked_from(&alice, "VoIP line", None).unwrap(),
        [("Bank".to_owned(), "Phone number".to_owned())]
    );

    // Another added and the first relabelled, then the first taken away.
    let edit = |related: &[&str], unrelate: &[&str]| commands::Changes {
        set_related: related
            .iter()
            .map(|spec| commands::related_spec(spec))
            .collect(),
        unrelate: unrelate.iter().map(|name| (*name).to_owned()).collect(),
        ..commands::Changes::default()
    };
    commands::update(
        &alice,
        "Bank",
        None,
        edit(&["Recovery mail=Recovery email", "VoIP line=Texts"], &[]),
    )
    .unwrap();
    let (overview, _) = commands::show(&alice, "Bank", None).unwrap();
    assert_eq!(
        commands::related_lines(&alice, &overview).unwrap(),
        ["VoIP line (Texts)", "Recovery mail (Recovery email)"]
    );
    // Archived, it's still listed, saying so.
    commands::archive(&alice, "Bank", None, "").unwrap();
    assert_eq!(
        commands::linked_from(&alice, "VoIP line", None).unwrap(),
        [("Bank".to_owned(), "Texts, archived".to_owned())]
    );
    commands::unarchive(&alice, "Bank", None).unwrap();
    commands::update(&alice, "Bank", None, edit(&[], &["VoIP line"])).unwrap();
    assert!(
        commands::linked_from(&alice, "VoIP line", None)
            .unwrap()
            .is_empty()
    );
    assert!(commands::update(&alice, "Bank", None, edit(&[], &["VoIP line"])).is_err());
}
