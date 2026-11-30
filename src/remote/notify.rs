//! The phone app's notification policy: what it pushes by itself about a
//! tab. It pushes a tab that starts waiting on you (a prompt) and a
//! reminder come due (a notice) while Settings' `phone` is on, and nothing
//! else. The setting is read as each push goes out, so a change takes
//! effect with the next one.

use serde_json::Value;

use crate::settings::Key;

/// What the phone may push by itself about a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The tab started waiting on you.
    Prompts,
    /// Its reminder came due.
    Notices,
}

/// Whether a push of `kind` goes out, by `settings`.
pub fn pushes(settings: &dyn Fn(Key) -> Option<Value>, _kind: Kind) -> bool {
    settings(Key::PHONE) == Some(Value::Bool(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_pushes_prompts_and_reminders_while_it_is_on() {
        let on = |k: Key| (k == Key::PHONE).then_some(Value::Bool(true));
        let off = |_: Key| None;
        assert!(pushes(&on, Kind::Prompts));
        assert!(pushes(&on, Kind::Notices));
        assert!(!pushes(&off, Kind::Prompts));
        assert!(!pushes(&off, Kind::Notices));
    }
}
