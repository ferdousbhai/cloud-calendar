//! Every linked account as one calendar. An account's failure never fails a listing: it comes
//! back as a warning next to what the other accounts returned.

use std::sync::Arc;

use crate::config::Config;
use crate::error::{Error, ErrorKind, Result};
use crate::provider::{self, AccountStatus, AccountWarning, Provider, SeriesSupport};
use crate::types::*;

#[derive(Clone)]
pub struct Calendars {
    pub accounts: Vec<Arc<dyn Provider>>,
    /// Configured accounts that couldn't be opened (unknown provider, …).
    pub broken: Vec<AccountWarning>,
}

#[derive(Debug, Clone)]
pub struct Listing<T> {
    pub items: Vec<T>,
    pub warnings: Vec<AccountWarning>,
}

impl<T> Default for Listing<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

impl Calendars {
    pub fn new(accounts: Vec<Arc<dyn Provider>>) -> Self {
        Self {
            accounts,
            broken: Vec::new(),
        }
    }

    pub fn from_config(config: &Config) -> Self {
        let mut out = Self::new(Vec::new());
        for (name, cfg) in &config.accounts {
            match provider::open(name, cfg) {
                Ok(p) => out.accounts.push(p),
                Err(e) => out.broken.push(AccountWarning::new(name, &e)),
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }

    /// The account an ID belongs to.
    pub fn account_for(&self, id: &str) -> Result<&dyn Provider> {
        self.accounts
            .iter()
            .find(|p| p.owns(id))
            .map(|p| p.as_ref())
            .ok_or_else(|| {
                let account = id.split(':').next().unwrap_or("");
                Error::new(
                    ErrorKind::NotFound,
                    format!("no linked account \"{account}\" for {id} (see `cloud-calendar account list`)"),
                )
            })
    }

    fn each<T: Send>(&self, f: impl Fn(&dyn Provider) -> Result<Vec<T>> + Sync) -> Listing<T> {
        let results = crate::concurrency::map(&self.accounts, |p| f(p.as_ref()));
        let mut out = Listing {
            items: Vec::new(),
            warnings: self.broken.clone(),
        };
        for (account, result) in self.accounts.iter().zip(results) {
            let name = account.name();
            let result = result.unwrap_or_else(|_| {
                Err(Error::new(
                    ErrorKind::AccountUnavailable,
                    format!("{name}: failed unexpectedly"),
                ))
            });
            match result {
                Ok(items) => out.items.extend(items),
                Err(e) => out.warnings.push(AccountWarning::new(name, &e)),
            }
        }
        out
    }

    pub fn statuses(&self) -> Vec<AccountStatus> {
        crate::concurrency::map(&self.accounts, |p| p.status())
            .into_iter()
            .filter_map(|r| r.ok())
            .collect()
    }

    pub fn calendars(&self) -> Listing<Calendar> {
        let mut l = self.each(|p| p.calendars());
        l.items
            .sort_by_cached_key(|c| (c.account.clone(), c.name.to_lowercase()));
        l
    }

    /// Events in the range across every account, in start order.
    pub fn events(&self, range: &Range) -> Listing<Event> {
        let mut l = self.each(|p| p.events(range));
        l.items.sort_by_cached_key(Event::sort_key);
        l
    }

    /// One event in full, from the account its ID names.
    pub fn event(&self, id: &str) -> Result<EventDetail> {
        self.account_for(id)?.event(id)
    }

    /// Whether `id` is written as an event's ID of one of the linked accounts is. Nothing is read.
    pub fn is_event_id(&self, id: &str) -> bool {
        provider::valid_event_id(id) && self.account_for(id).is_ok_and(|account| account.is_event_id(id))
    }

    /// These calendars narrowed to the account named, or an error when no such account is linked.
    pub fn only(&self, account: &str) -> Result<Self> {
        let only = Self {
            accounts: self.accounts.iter().filter(|p| p.name() == account).cloned().collect(),
            broken: self.broken.iter().filter(|b| b.account == account).cloned().collect(),
        };
        if only.accounts.is_empty() && only.broken.is_empty() {
            return Err(Error::new(
                ErrorKind::NotFound,
                format!("no linked account \"{account}\" (see `cloud-calendar account list`)"),
            ));
        }
        Ok(only)
    }

    /// Events in the range with every one of `words` in the title, the location or the notes, whatever the case,
    /// across every account: those not over at `now` first, the soonest first, then the past, the latest first.
    /// Every account's events of the range are read and matched here, so a word matches alike in each (a part of a
    /// word too, which Google's own search would not find); an account that fails is a warning, and was not searched.
    pub fn search(&self, words: &[String], range: &Range, now: chrono::DateTime<chrono::Utc>) -> Listing<Event> {
        let mut l = self.each(|p| p.events(range));
        l.items.retain(|e| e.has_words(words));
        soonest_first(&mut l.items, now);
        l
    }

    pub fn create(&self, event: &NewEvent) -> Result<String> {
        if event.title.trim().is_empty() {
            return Err(Error::bad_request("an event needs a title"));
        }
        self.account_for(&event.calendar_id)?.create(event)
    }

    /// Changes an event; returns its ID afterwards (see `Provider::update`).
    pub fn update(&self, id: &str, change: &EventChange) -> Result<String> {
        if change.title.as_deref().is_some_and(|t| t.trim().is_empty()) {
            return Err(Error::bad_request("an event's title can't be empty"));
        }
        self.account_for(id)?.update(id, change)
    }

    /// What can be done here to the repeating event `id` belongs to, and the service's name.
    pub fn series_support(&self, id: &str) -> Result<(SeriesSupport, String)> {
        let a = self.account_for(id)?;
        Ok((a.series_support(), a.label().to_string()))
    }

    /// What an edit of `id` does beyond the change asked for, if anything.
    pub fn edit_caveat(&self, id: &str) -> Option<String> {
        self.account_for(id).ok()?.edit_caveat().map(str::to_string)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.account_for(id)?.delete(id)
    }
}

/// What is not over at `now` in start order, then what is, the latest first.
pub fn soonest_first(events: &mut [Event], now: chrono::DateTime<chrono::Utc>) {
    events.sort_by_cached_key(|e| {
        let ahead = e.end.instant() > now;
        let (start, timed, title) = e.sort_key();
        let at = start.timestamp_millis();
        (!ahead, if ahead { at } else { -at }, timed, title)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn event(title: &str, day: u32, location: Option<&str>, notes: Option<&str>) -> Event {
        let at = |h| Time::At(Utc.with_ymd_and_hms(2026, 10, day, h, 0, 0).unwrap());
        Event {
            id: format!("icloud:home/{title}"),
            account: "icloud".into(),
            calendar_id: "icloud:home".into(),
            calendar: "Home".into(),
            color: None,
            title: title.into(),
            start: at(9),
            end: at(10),
            all_day: false,
            location: location.map(Into::into),
            notes: notes.map(Into::into),
            recurring: false,
        }
    }

    #[test]
    fn a_search_shows_what_is_ahead_soonest_first_and_then_the_past_latest_first() {
        let mut events = vec![
            event("long ago", 1, None, None),
            event("next week", 20, None, None),
            event("yesterday", 13, None, None),
            event("under way", 14, None, None),
            event("tomorrow", 15, None, None),
        ];
        soonest_first(&mut events, Utc.with_ymd_and_hms(2026, 10, 14, 9, 30, 0).unwrap());
        let order: Vec<&str> = events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(order, ["under way", "tomorrow", "next week", "yesterday", "long ago"]);
    }

    #[test]
    fn every_word_must_be_in_the_title_the_location_or_the_notes() {
        let dentist = event("Dentist", 14, Some("12 Harbour St"), Some("Bring the CARD"));
        assert!(dentist.has_words(&["dentist"]));
        assert!(dentist.has_words(&["DENT", "harbour", "card"]));
        assert!(!dentist.has_words(&["dentist", "lisbon"]));
        // Not its calendar, its account or its ID.
        assert!(!dentist.has_words(&["home"]) && !dentist.has_words(&["icloud"]));
        assert!(dentist.has_words::<&str>(&[]));
        assert!(event("Café Réunion", 14, None, None).has_words(&["café", "RÉUNION"]));
    }
}
