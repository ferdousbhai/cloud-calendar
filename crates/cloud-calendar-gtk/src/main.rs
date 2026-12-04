mod accounts;
mod editor;
mod recall_client;
mod ui;
mod work;

use gtk::{glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

/// The one name Omarchy knows the app by: the command, the package, the `.desktop` file, the icon and the Wayland app
/// id (the window's class in Hyprland).
pub const NAME: &str = "cloud-calendar";

/// The application's D-Bus name, which makes a second launch present the open window. A GApplication id needs a dot,
/// so it cannot be `NAME`; it stays the name it always had, so a running copy of an older version is still found.
pub const APP_ID: &str = "com.ferdousbhai.CloudCalendar";

/// The application's action that shows one event, its ID the parameter: what `open <id>` activates.
const SHOW_EVENT: &str = "show-event";

/// What the app was started to show, from its arguments: none, or `open`, is the window as it is, and `open <id>`
/// is that event, when the ID is written as an event's is. Anything else is not the window's to run.
fn wanted(args: &[std::ffi::OsString]) -> Result<Option<String>, String> {
    match args {
        [] => Ok(None),
        [open] if open == "open" => Ok(None),
        [open, id] if open == "open" => match id.to_str() {
            Some(id) if cloud_calendar_api::provider::valid_event_id(id) => Ok(Some(id.to_string())),
            _ => Err(format!("`open` takes an event's ID, and {id:?} is not one")),
        },
        _ => Err(
            "the window takes `open`, or `open <event id>`, and nothing else; the command line is `cloud-calendar`"
                .into(),
        ),
    }
}

fn main() -> glib::ExitCode {
    // `cloud-calendar open` runs this binary with no arguments, and `cloud-calendar open <id>` with `open` and the
    // ID, which it has checked; it is checked again here, where nothing else is taken.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let event = match wanted(&args) {
        Ok(event) => event,
        Err(problem) => {
            eprintln!("cloud-calendar: {problem}");
            return glib::ExitCode::FAILURE;
        }
    };
    omui::i18n::register_all(&[("en", include_str!("i18n/en.json"))]);
    // The QA scripts switch to a language of their own to see the window follow; release builds have no such catalog.
    #[cfg(feature = "qa")]
    omui::i18n::register("da", include_str!("../../../dev/qa/da.json"));
    // Kept here for as long as the application runs: the window's handlers hold it weakly.
    let ui: Rc<RefCell<Option<Rc<ui::Ui>>>> = Rc::default();
    let shown = ui.clone();
    let app = omui::application(
        APP_ID,
        NAME,
        "Cloud Calendar",
        include_str!("style.css"),
        // omui calls this only when the application has no window: at the start, and for a launch that arrives
        // while it is finishing a save after its window was closed. A closed window is gone, so each gets a new one.
        move |app| {
            let new = ui::Ui::new(app);
            new.present();
            ui.replace(Some(new));
        },
    );
    // `open <id>`: an action of the application's, so that the launch that asks reaches the app already running
    // (GApplication sends an action to the first instance) as it does its own. It makes or presents the window as
    // a launch does, then shows the event. What arrives is checked again: anything on the session bus can send it.
    let show = gtk::gio::SimpleAction::new(SHOW_EVENT, Some(glib::VariantTy::STRING));
    let weak = app.downgrade();
    show.connect_activate(move |_, id| {
        let (Some(app), Some(id)) = (weak.upgrade(), id.and_then(|id| id.str())) else {
            return;
        };
        if !cloud_calendar_api::provider::valid_event_id(id) {
            return;
        }
        app.activate();
        // The window of now: one that was closed is still kept here, and is not the one to show anything in.
        let window = shown.borrow().clone().filter(|ui| ui.window.application().is_some());
        if let Some(ui) = window {
            ui.show_event(id);
        }
    });
    app.add_action(&show);
    // Registered here, not by `run`, to know which instance this is before the action is sent: this one's own
    // action, or the first instance's. Without a session bus (as in QA) the app is its own first instance.
    if let Some(id) = event
        && app.register(gtk::gio::Cancellable::NONE).is_ok()
    {
        app.activate_action(SHOW_EVENT, Some(&id.to_variant()));
    }
    // The program's name alone: `open`, if given, is not for GApplication's own option parsing.
    app.run_with_args(&[NAME])
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_catalogs_match_the_sources() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        omui::i18n::CatalogCheck::new(root.join("src"), root.join("src/i18n")).assert_ok();
    }

    /// The notifications' strings are the library's, which has no GTK to run omui's check: it is run from here.
    #[test]
    fn the_notification_catalogs_match_their_sources() {
        let api = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../cloud-calendar-api/src");
        omui::i18n::CatalogCheck::new(api.clone(), api.join("i18n")).assert_ok();
    }

    /// What the window takes on its command line: nothing, `open`, or `open` and one event's ID.
    #[test]
    fn the_window_is_started_with_open_and_one_events_id_or_nothing() {
        let args = |words: &[&str]| words.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        assert_eq!(super::wanted(&args(&[])), Ok(None));
        assert_eq!(super::wanted(&args(&["open"])), Ok(None));
        for id in [
            "icloud:home/dentist",
            "google:me@gmail.com/s1_20261012T080000Z~20261012T080000Z",
            "hey:401@2026-10-14",
        ] {
            assert_eq!(super::wanted(&args(&["open", id])), Ok(Some(id.to_string())));
        }
        for wrong in [
            &["open", "dentist"][..],
            &["open", "-icloud:home/dentist"],
            &["open", "icloud:home/den\ntist"],
            &["open", ""],
            &["open", "icloud:home/dentist", "icloud:home/trip"],
            &["icloud:home/dentist"],
            &["today"],
            &["--help"],
        ] {
            assert!(super::wanted(&args(wrong)).is_err(), "{wrong:?}");
        }
    }

    /// Every file that carries the name: the desktop entry is named by it, opens the window through it, and tells
    /// Hyprland the class the window has.
    #[test]
    fn the_desktop_entry_is_the_one_name() {
        let entry = include_str!("../data/cloud-calendar.desktop");
        for line in [
            "Exec=cloud-calendar open",
            "Icon=cloud-calendar",
            "StartupWMClass=cloud-calendar",
        ] {
            assert!(entry.lines().any(|l| l == line), "{line} is missing");
        }
        assert_eq!(super::NAME, "cloud-calendar");
        assert!(gtk::gio::Application::id_is_valid(super::APP_ID));
    }
}
