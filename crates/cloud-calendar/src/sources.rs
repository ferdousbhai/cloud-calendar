//! What a command showed, said to an agent's harness that asked: where `GHOST_SOURCES` names a file, each event a
//! command lists, finds or shows in full is a line added to it, one JSON object an event. Ghost draws them as cards under its answer (its
//! CONTRACTS.md, "Sources"). Nothing is written where the variable is not set, and a file that cannot be written
//! changes nothing the command does.
use std::io::Write;
use std::path::Path;

use cloud_calendar_api::Event;
use serde_json::json;

/// The events of one listing that are said: Ghost reads the first 400 lines of a turn and shows a handful.
const MOST: usize = 100;
/// The characters of a title, a calendar's name or the text that are said: a line stays far under 8,000 bytes.
const LONGEST: usize = 300;

/// The first `LONGEST` characters, with the white space at the ends gone.
fn clip(text: &str) -> String {
    text.trim()
        .chars()
        .take(LONGEST)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// How a command showed an event: among a listing's or a search's results, or in full (`event show`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Listed,
    Read,
}

/// One line an event: the app, the event's id (an occurrence of a repeating event has its own), how it was shown,
/// its title, its calendar, when it starts (Unix milliseconds) and where it is, or else the first words of its
/// notes. The id is the one `cloud-calendar open <id>` takes, the command Ghost is to open a card's event by.
fn lines<'a>(events: impl IntoIterator<Item = &'a Event>, how: How) -> String {
    let mut out = String::new();
    for e in events.into_iter().take(MOST) {
        let mut line = json!({
            "app": "cloud-calendar",
            "id": e.id,
            "how": match how {
                How::Listed => "listed",
                How::Read => "read",
            },
            "title": clip(&e.title),
            "at": e.start.instant().timestamp_millis(),
        });
        let from = clip(&e.calendar);
        if !from.is_empty() {
            line["from"] = json!(from);
        }
        let text = [&e.location, &e.notes]
            .into_iter()
            .flatten()
            .map(|text| clip(text))
            .find(|text| !text.is_empty());
        if let Some(text) = text {
            line["text"] = json!(text);
        }
        out.push_str(&line.to_string());
        out.push('\n');
    }
    out
}

fn say_to<'a>(file: &Path, events: impl IntoIterator<Item = &'a Event>, how: How) {
    let lines = lines(events, how);
    if lines.is_empty() {
        return;
    }
    // Added to, never rewritten: other commands of the same turn say theirs in the same file.
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).create(true).open(file) {
        let _ = file.write_all(lines.as_bytes());
    }
}

/// Say the events a command showed, and how, where a harness asked.
pub fn say<'a>(events: impl IntoIterator<Item = &'a Event>, how: How) {
    if let Some(file) = std::env::var_os("GHOST_SOURCES").filter(|file| !file.is_empty()) {
        say_to(Path::new(&file), events, how);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloud_calendar_api::Time;

    fn event(id: &str, title: &str, location: Option<&str>, notes: Option<&str>) -> Event {
        Event {
            id: id.into(),
            account: "icloud".into(),
            calendar_id: "icloud:home".into(),
            calendar: "Home".into(),
            color: None,
            title: title.into(),
            start: Time::At(chrono::DateTime::from_timestamp_millis(1_760_000_000_000).unwrap()),
            end: Time::At(chrono::DateTime::from_timestamp_millis(1_760_003_600_000).unwrap()),
            all_day: false,
            location: location.map(Into::into),
            notes: notes.map(Into::into),
            recurring: false,
        }
    }

    #[test]
    fn each_event_a_command_listed_is_a_line_added_to_the_file() {
        let dir = std::env::temp_dir().join(format!("cloud-calendar-sources-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sources.jsonl");
        let mut nameless = event("icloud:home/bare", "Bare", Some("  "), None);
        nameless.calendar = String::new();
        say_to(
            &file,
            &[
                event(
                    "icloud:home/dentist",
                    "Dentist",
                    Some("12 Harbour St"),
                    Some("Bring the card"),
                ),
                nameless,
            ],
            How::Listed,
        );
        say_to(
            &file,
            &[event("hey:401@2026-10-14", "Lunch", None, Some(&"é".repeat(400)))],
            How::Read,
        );
        say_to(&file, &[], How::Listed);
        let said: Vec<serde_json::Value> = std::fs::read_to_string(&file)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            said.len(),
            3,
            "the second call adds to the first, and no events add nothing"
        );
        assert_eq!(
            said[0],
            json!({ "app": "cloud-calendar", "id": "icloud:home/dentist", "how": "listed", "title": "Dentist", "from": "Home", "at": 1_760_000_000_000i64, "text": "12 Harbour St" })
        );
        assert_eq!(
            said[1],
            json!({ "app": "cloud-calendar", "id": "icloud:home/bare", "how": "listed", "title": "Bare", "at": 1_760_000_000_000i64 }),
            "what an event lacks is left out"
        );
        assert_eq!(
            (&said[2]["id"], &said[2]["how"]),
            (&json!("hey:401@2026-10-14"), &json!("read")),
            "an event shown in full is read"
        );
        // What a line names an event by is what `cloud-calendar open` takes.
        assert!(
            said.iter()
                .all(|line| cloud_calendar_api::provider::valid_event_id(line["id"].as_str().unwrap()))
        );
        assert_eq!(
            said[2]["text"].as_str().map(|text| text.chars().count()),
            Some(LONGEST),
            "notes stand in for a place, cut between characters"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_long_listing_says_its_first_hundred_and_a_file_that_cannot_be_written_is_no_failure() {
        let many: Vec<Event> = (0..150)
            .map(|n| event(&format!("icloud:home/{n}"), "Run", None, None))
            .collect();
        let said = lines(&many, How::Listed);
        assert_eq!(said.lines().count(), MOST);
        assert!(said.lines().all(|line| line.len() < 8000));
        say_to(Path::new("/nonexistent-directory/sources.jsonl"), &many, How::Listed);
    }
}
