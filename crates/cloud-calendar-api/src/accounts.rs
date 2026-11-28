//! Linking, signing in to and unlinking accounts: the same steps for the CLI and the app.
//!
//! - iCloud: the one sign-in icloud-session holds for every app. Linking asks it to sign in
//!   (its own window) when it isn't; unlinking leaves it signed in, since other apps share it.
//! - Google: the sign-in Cloudmail or Cloud Contacts has on this computer when there is one
//!   (`Google::adopt`), else `gws auth login` in the browser, with Cloud Calendar's built-in OAuth
//!   client. An account whose own sign-in works always gets the browser: that is how to change
//!   to another Google account.
//! - HEY: `hey auth login` in the browser, kept in the keyring by hey itself.

use std::sync::mpsc;
use std::time::Duration;

use crate::config::{self, AccountConfig, Config};
use crate::error::{Error, ErrorKind, Result};
use crate::google::Google;
use crate::hey::Hey;
use crate::provider;

/// How long a browser or window sign-in may take.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(600);

/// What to link.
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    ICloud,
    /// `address`: the Google address the account is for, when it matters which. `browser`: sign in in the
    /// browser even when another Cloud app has a sign-in that could be taken over, for an account none has.
    Google {
        address: Option<String>,
        browser: bool,
    },
    Hey {
        account: Option<String>,
    },
}

impl Link {
    pub fn provider(&self) -> &'static str {
        match self {
            Link::ICloud => "icloud",
            Link::Google { .. } => "google",
            Link::Hey { .. } => "hey",
        }
    }
}

fn session_error(e: icloud_session::Error) -> Error {
    crate::icloud::session_error(e, "icloud")
}

/// Asks icloud-session to sign in, unless it is, and waits until it is (or its window closes).
pub fn icloud_sign_in() -> Result<()> {
    if icloud_session::status().map_err(session_error)?.signed_in {
        return Ok(());
    }
    // Watching before asking, so the answer can't come in between.
    let watch = icloud_session::watch().map_err(session_error)?;
    icloud_session::sign_in().map_err(session_error)?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut opened = false;
        for st in watch {
            if st.signed_in {
                let _ = tx.send(Ok(()));
                return;
            }
            if st.signing_in {
                opened = true;
            } else if opened {
                let _ = tx.send(Err(Error::new(
                    ErrorKind::AccountAuth,
                    "iCloud: the sign-in window was closed before signing in",
                )));
                return;
            }
        }
        let _ = tx.send(Err(Error::new(
            ErrorKind::AccountUnavailable,
            "iCloud: icloud-session went away during the sign-in",
        )));
    });
    rx.recv_timeout(SIGN_IN_TIMEOUT).unwrap_or_else(|_| {
        Err(Error::new(
            ErrorKind::AccountAuth,
            "iCloud: the sign-in wasn't finished within 10 minutes",
        ))
    })
}

/// `adding`: a new account, which must not be of a Google address another account here has. `want`: the Google
/// address a new account is for. `browser`: no other app's sign-in is taken over.
fn sign_in(name: &str, cfg: &AccountConfig, adding: bool, want: Option<&str>, browser: bool) -> Result<String> {
    match cfg.provider(name) {
        "icloud" => {
            icloud_sign_in()?;
            let who = icloud_session::status()
                .map_err(session_error)?
                .apple_id
                .unwrap_or_default();
            Ok(format!("signed in to iCloud as {who}"))
        }
        "google" => {
            let google = Google::new(name, cfg);
            let linked = |address: &str| google.others().into_iter().find(|(linked, _)| linked == address);
            if let Some(want) = want
                && let Some((_, other)) = linked(want)
            {
                return Err(Error::bad_request(format!("{want} is already linked here as {other}")));
            }
            if !browser
                && !google.works()
                && let Some((address, app)) = google.adopt(want)
            {
                return Ok(format!("signed in to Google as {address}, with the sign-in from {app}"));
            }
            google.login()?;
            let Some(address) = google.address() else {
                return Ok("signed in to Google".into());
            };
            if adding && let Some((_, other)) = linked(&address) {
                let _ = google.forget();
                return Err(Error::bad_request(format!(
                    "{address} is already linked here as {other}: choose another Google account in the browser"
                )));
            }
            if let Some(want) = want.filter(|want| *want != address) {
                let _ = google.forget();
                return Err(Error::bad_request(format!(
                    "the browser signed in to {address}, not {want}: choose {want} there"
                )));
            }
            Ok(format!("signed in to Google as {address}"))
        }
        "hey" => {
            let hey = Hey::new(name, cfg);
            if !hey.signed_in()? {
                hey.login()?;
            }
            hey.check_keyring()?;
            Ok("signed in to HEY".into())
        }
        other => Err(Error::new(ErrorKind::Config, format!("unknown provider {other}"))),
    }
}

/// The name another account of `provider` gets when none is asked for: the provider's while it is free, then
/// `google-2`, `google-3`, … The window's Google button links one more Google account each time.
pub fn next_name(provider: &str) -> Result<String> {
    let config = config::load()?;
    Ok(std::iter::once(provider.to_string())
        .chain((2..).map(|n| format!("{provider}-{n}")))
        .find(|name| !config.accounts.contains_key(name))
        .unwrap_or_default())
}

/// The Google addresses another account could take over from Cloudmail or Cloud Contacts, each with that app's
/// name (`Google::candidates`): with several, the window asks which one is meant. It asks Google about each
/// sign-in, so it is not for the main thread.
pub fn google_candidates() -> Result<Vec<(String, &'static str)>> {
    let name = next_name("google")?;
    Ok(Google::new(&name, &AccountConfig::default()).candidates())
}

/// Links an account and signs in to it; returns its name and what happened.
pub fn add(name: Option<&str>, link: Link) -> Result<(String, String)> {
    let provider = link.provider();
    let name = name.map(str::to_string).unwrap_or_else(|| provider.to_string());
    if !provider::valid_name(&name) {
        return Err(Error::bad_request(format!(
            "\"{name}\" can't be an account name: use lowercase letters, digits and dashes"
        )));
    }
    // Checked before the sign-in, and again after it under the config lock: the sign-in can take
    // minutes, and accounts may be linked or removed meanwhile.
    let free = |config: &Config| {
        if config.accounts.contains_key(&name) {
            return Err(Error::bad_request(format!(
                "an account named {name} is already linked; link another with `--name <name>`"
            )));
        }
        if provider == "icloud" && config.accounts.iter().any(|(n, c)| c.provider(n) == "icloud") {
            return Err(Error::bad_request(
                "iCloud is already linked: icloud-session holds one iCloud sign-in for every app",
            ));
        }
        Ok(())
    };
    free(&config::load()?)?;
    let mut cfg = AccountConfig {
        provider: (name != provider).then(|| provider.to_string()),
        ..Default::default()
    };
    match &link {
        Link::ICloud | Link::Google { .. } => {}
        Link::Hey { account } => cfg.account = account.clone().filter(|a| !a.trim().is_empty()),
    }
    let (want, browser) = match &link {
        Link::Google { address, browser } => (address.as_deref().map(|a| a.trim().to_lowercase()), *browser),
        _ => (None, false),
    };
    let note = sign_in(&name, &cfg, true, want.as_deref().filter(|a| !a.is_empty()), browser)?;
    config::update(|config| {
        free(config)?;
        config.accounts.insert(name.clone(), cfg);
        Ok(())
    })?;
    Ok((name, note))
}

/// Signs in to a linked account again.
pub fn login(name: &str) -> Result<String> {
    let config = config::load()?;
    let cfg = config
        .accounts
        .get(name)
        .ok_or_else(|| Error::new(ErrorKind::NotFound, format!("no account named {name}")))?;
    sign_in(name, cfg, false, None, false)
}

/// Unlinks an account and forgets what Cloud Calendar kept for it.
pub fn remove(name: &str) -> Result<String> {
    config::update(|config| {
        let cfg = config
            .accounts
            .remove(name)
            .ok_or_else(|| Error::new(ErrorKind::NotFound, format!("no account named {name}")))?;
        let note = match cfg.provider(name) {
            "google" => {
                Google::new(name, &cfg).forget().map_err(|e| {
                    Error::new(
                        ErrorKind::AccountUnavailable,
                        format!("could not remove the Google sign-in: {e}"),
                    )
                })?;
                "signed out of Google on this computer"
            }
            "icloud" => "iCloud stays signed in for your other apps (icloud-session)",
            _ => "hey stays signed in for its own use",
        };
        Ok(format!("unlinked {name}: {note}; its calendars are untouched"))
    })
}
