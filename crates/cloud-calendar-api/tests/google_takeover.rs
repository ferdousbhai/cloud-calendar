//! Which Google addresses another account could take over from Cloudmail and Cloud Contacts, and linking one in
//! the browser instead: what the window's Google button asks and does. The stand-in `gws` of the CLI's tests in a
//! home of its own; no Google account, no browser. One test, since it sets this process's environment.

use cloud_calendar_api::accounts::{self, Link};
use cloud_calendar_api::google;
use std::path::Path;

/// A Google sign-in as fake-gws keeps one, in another Cloud app's directory.
fn sibling_sign_in(config: &Path, app_account: &str, user: &str, scopes: &[&str]) {
    let dir = config.join(app_account);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(".encryption_key"), "key").unwrap();
    let status = serde_json::json!({ "token_valid": !user.is_empty(), "user": user, "scopes": scopes });
    std::fs::write(dir.join("credentials.enc"), status.to_string()).unwrap();
}

#[test]
fn the_addresses_to_choose_from_and_another_account_in_the_browser() {
    let home = std::env::temp_dir().join(format!("cloud-calendar-takeover-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let config = home.join("config");
    std::fs::create_dir_all(config.join("cloud-calendar")).unwrap();
    let log = home.join("gws.log");
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cloud-calendar/tests/fake-gws");
    // SAFETY: this file's only test, so no other thread reads the environment meanwhile.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CONFIG_HOME", &config);
        std::env::set_var("CLOUD_CALENDAR_GWS_COMMAND", &fake);
        std::env::set_var("CLOUD_CALENDAR_BROWSER", "true");
        std::env::set_var("FAKE_GWS_LOG", &log);
        std::env::set_var("FAKE_GWS_SECRET", google::GOOGLE_CLIENT_SECRET);
        std::env::remove_var(google::CLIENT_ID_ENV);
        std::env::remove_var(google::CLIENT_SECRET_ENV);
    }
    let logins = || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.starts_with("auth\tlogin"))
            .count()
    };
    let candidates = || accounts::google_candidates().unwrap();

    assert!(candidates().is_empty(), "no other app is signed in");
    sibling_sign_in(&config, "cloudmail/gws/gmail", "Sam@Gmail.com", &google::SCOPES);
    sibling_sign_in(&config, "cloudmail/gws/work", "work@example.com", &google::SCOPES);
    // The same address in the other app is the one choice; one Google no longer takes and one without the
    // calendar permissions are none.
    sibling_sign_in(&config, "cloud-contacts/gws/google", "sam@gmail.com", &google::SCOPES);
    sibling_sign_in(&config, "cloud-contacts/gws/gone", "", &google::SCOPES);
    sibling_sign_in(
        &config,
        "cloud-contacts/gws/narrow",
        "narrow@example.com",
        &[google::SCOPES[0]],
    );
    let both = vec![
        ("sam@gmail.com".to_string(), "Cloudmail"),
        ("work@example.com".to_string(), "Cloudmail"),
    ];
    assert_eq!(candidates(), both);

    // "Another account…": the browser, though there are sign-ins to take over.
    unsafe { std::env::set_var("FAKE_GWS_USER", "new@example.com") };
    let another = Link::Google {
        address: None,
        browser: true,
    };
    let (name, note) = accounts::add(Some("google"), another).unwrap();
    assert_eq!(
        (name.as_str(), note.as_str()),
        ("google", "signed in to Google as new@example.com")
    );
    assert_eq!(logins(), 1);
    assert_eq!(
        std::fs::read_to_string(config.join("cloud-calendar/gws/google/address")).unwrap(),
        "new@example.com"
    );
    assert_eq!(candidates(), both, "neither address is linked here yet");

    // One of the two, chosen: its sign-in is taken over, and the other is what is left to choose.
    let chosen = Link::Google {
        address: Some("work@example.com".into()),
        browser: false,
    };
    let (name, note) = accounts::add(Some(&accounts::next_name("google").unwrap()), chosen).unwrap();
    assert_eq!(
        (name.as_str(), note.as_str()),
        (
            "google-2",
            "signed in to Google as work@example.com, with the sign-in from Cloudmail"
        )
    );
    assert_eq!(logins(), 1);
    assert_eq!(candidates(), both[..1]);

    // A client of your own shares no sign-in with the other apps.
    unsafe {
        std::env::set_var(google::CLIENT_ID_ENV, "own.apps.googleusercontent.com");
        std::env::set_var(google::CLIENT_SECRET_ENV, "own-secret");
    }
    assert!(candidates().is_empty());
    let _ = std::fs::remove_dir_all(&home);
}
