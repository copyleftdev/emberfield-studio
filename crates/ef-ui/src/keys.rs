//! The shortcuts the user can change: reading one from a key press, and writing one out.

use crate::bridge;
use crate::model::App;
use ef_api::{Chord, Command, KeyName, Keys};
use leptos::ev::KeyboardEvent;
use leptos::prelude::*;

impl App {
    /// The shortcuts in force.
    pub fn keys(self) -> Keys {
        self.prefs().keys
    }

    /// The shortcuts in force, read without subscribing: for an event handler.
    pub fn keys_now(self) -> Keys {
        self.status
            .with_untracked(|s| s.as_ref().map(|s| s.prefs.keys).unwrap_or_default())
    }

    /// Whether this key press is the shortcut for `command`.
    pub fn pressed(self, ev: &KeyboardEvent, command: Command) -> bool {
        chord_of(ev) == Some(self.keys_now().of(command))
    }
}

/// The shortcut a key press is: Ctrl or ⌘ held, and a letter, a digit or Enter. Anything else,
/// a bare modifier included, is no shortcut.
pub(crate) fn chord_of(ev: &KeyboardEvent) -> Option<Chord> {
    if !(ev.ctrl_key() || ev.meta_key()) || ev.alt_key() {
        return None;
    }
    let name = ev.key();
    let key = if name == "Enter" {
        KeyName::Enter
    } else {
        let mut chars = name.chars();
        let (first, rest) = (chars.next()?, chars.next());
        if rest.is_some() || !first.is_ascii_alphanumeric() {
            return None;
        }
        KeyName::Char(first.to_ascii_lowercase())
    };
    Some(Chord {
        key,
        shift: ev.shift_key(),
    })
}

/// A shortcut as this platform writes it: `⌘ ⇧ Z` on a Mac, `Ctrl+Shift+Z` elsewhere.
pub(crate) fn label(chord: Chord) -> String {
    let key = match chord.key {
        KeyName::Enter => "Enter".to_owned(),
        KeyName::Char(key) => key.to_ascii_uppercase().to_string(),
    };
    match (bridge::is_mac(), chord.shift) {
        (true, true) => format!("⌘ ⇧ {key}"),
        (true, false) => format!("⌘ {key}"),
        (false, true) => format!("Ctrl+Shift+{key}"),
        (false, false) => format!("Ctrl+{key}"),
    }
}

/// The key of a shortcut as the query editor's own key handler compares it.
pub(crate) fn key_text(chord: Chord) -> String {
    match chord.key {
        KeyName::Enter => "enter".to_owned(),
        KeyName::Char(key) => key.to_string(),
    }
}
