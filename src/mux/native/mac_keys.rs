//! The keys as the macOS app takes them. There Cmd is `M-` (`M-d` is
//! Cmd-d) and Option types letters, but some Cmd keys are macOS's or every
//! Mac app's (`KEPT`), so a binding on one of those moves: Ctrl is added,
//! or Shift where it has Ctrl already, and again until it lands on a key
//! neither kept nor bound (`M-c` is Ctrl-Cmd-c, `M-Space`
//! Ctrl-Cmd-Shift-Space). A kept key with no binding moves the same way,
//! after them, since a box or a program may take it (the reminder box's
//! `M-x`). The rule is here alone: the app is sent what each
//! bound key is pressed as (`wire::Keys`), which it undoes as it sends one,
//! and the menu bar's list (`commands`) shows a command's key by the same
//! table (`Pressed`), in the Mac's marks (`marks`).
//!
//! Keys here are written as everywhere else, Cmd as Alt, so a table of them
//! is compared with the bindings' as it is. The keys the Mac keeps with
//! Option (Cmd-Option-h and the rest) have no such writing: no binding can
//! land on one, and the app leaves every key with both to macOS.

use std::collections::{HashMap, HashSet};

use super::wire::Keys;
use crate::mux::input::{Key, KeyCode, Mods};
use crate::mux::keys::Bindings;

/// The keys left to macOS and what every Mac app does with them.
const KEPT: [&str; 13] = [
    "M-c",
    "M-v",
    "M-x",
    "M-h",
    "M-q",
    "M-w",
    "M-m",
    "M-Tab",
    "M-Space",
    "C-M-d",
    "C-M-f",
    "C-M-q",
    "C-M-Space",
];

fn kept() -> impl Iterator<Item = Key> {
    KEPT.iter().filter_map(|k| Key::parse(k))
}

/// What each bound or kept key is pressed as in the app; one with nowhere left to
/// move to isn't in it.
pub(super) struct Pressed(HashMap<Key, Key>);

impl Pressed {
    pub(super) fn new(bindings: &Bindings) -> Pressed {
        // The prefix's own keys too, one table for both, so a key is
        // pressed the same way after the prefix as alone.
        let bound: HashSet<Key> = bindings
            .root
            .keys()
            .chain(bindings.prefix.keys())
            .chain([&bindings.prefix_key])
            .map(Key::normalized)
            .collect();
        let kept: HashSet<Key> = kept().collect();
        let (mut moving, staying): (Vec<Key>, Vec<Key>) =
            bound.iter().partition(|k| kept.contains(k));
        moving.sort_by_key(Key::notation);
        // The bindings' first, so none gives way to a key with none.
        moving.extend(self::kept().filter(|k| !bound.contains(k)));
        let mut taken = bound.clone();
        let mut pressed: HashMap<Key, Key> = staying.into_iter().map(|k| (k, k)).collect();
        for key in moving {
            let is_free = |k: &Key| !kept.contains(k) && !taken.contains(k);
            let to = std::iter::successors(further(key), |k| further(*k)).find(is_free);
            if let Some(to) = to {
                taken.insert(to);
                pressed.insert(key, to);
            }
        }
        Pressed(pressed)
    }

    /// What the app needs to send the keys: the ones it leaves to macOS, and
    /// each bound key as it is pressed, with the key it is.
    pub(super) fn table(&self) -> Keys {
        let mut bound: Vec<(Key, Key)> = self.0.iter().map(|(key, to)| (*to, *key)).collect();
        bound.sort_by_key(|(_, key)| key.notation());
        Keys {
            kept: kept().collect(),
            bound,
        }
    }

    /// Keys one after another (`M-b d`) as they are pressed, one no binding
    /// has as itself; `None` when one can't be pressed.
    pub(super) fn sequence(&self, notation: &str) -> Option<Vec<Key>> {
        notation
            .split(' ')
            .map(|k| {
                let key = Key::parse(k)?.normalized();
                let is_free = !kept().any(|k| k == key);
                self.0.get(&key).copied().or(is_free.then_some(key))
            })
            .collect()
    }
}

/// A key moved a step by the rule, until it has every modifier.
fn further(key: Key) -> Option<Key> {
    let mods = match key.mods {
        Mods { ctrl: false, .. } => Mods::CTRL,
        Mods { shift: false, .. } => Mods::SHIFT,
        _ => return None,
    };
    // A letter Shift made a capital keeps it as Ctrl makes it lowercase.
    let was_capital = matches!(key.code, KeyCode::Char(c) if c.is_uppercase());
    let held = if was_capital { Mods::SHIFT } else { Mods::NONE };
    let moved = Key::new(key.code, key.mods.union(mods).union(held)).normalized();
    (moved != key).then_some(moved)
}

/// A key in the Mac's marks: `⌃⇧⌘Space`.
pub(super) fn marks(key: &Key) -> String {
    let key = key.normalized();
    let is_capital = matches!(key.code, KeyCode::Char(c) if c.is_uppercase());
    let is_shifted = key.mods.shift || is_capital || key.code == KeyCode::BackTab;
    let mut out = String::new();
    for (is_held, mark) in [(key.mods.ctrl, '⌃'), (is_shifted, '⇧'), (key.mods.alt, '⌘')] {
        if is_held {
            out.push(mark);
        }
    }
    match key.code {
        KeyCode::Char(' ') => out.push_str("Space"),
        KeyCode::Char(c) => out.extend(c.to_uppercase()),
        KeyCode::F(n) => out.push_str(&format!("F{n}")),
        KeyCode::Enter => out.push('↩'),
        KeyCode::Tab | KeyCode::BackTab => out.push('⇥'),
        KeyCode::Backspace => out.push('⌫'),
        KeyCode::Delete => out.push('⌦'),
        KeyCode::Esc => out.push('⎋'),
        KeyCode::Left => out.push('←'),
        KeyCode::Right => out.push('→'),
        KeyCode::Up => out.push('↑'),
        KeyCode::Down => out.push('↓'),
        KeyCode::Home => out.push('↖'),
        KeyCode::End => out.push('↘'),
        KeyCode::PageUp => out.push('⇞'),
        KeyCode::PageDown => out.push('⇟'),
        KeyCode::Insert => out.push_str("Insert"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pressed(bindings: &Bindings, key: &str) -> Option<String> {
        let keys = Pressed::new(bindings).sequence(key)?;
        Some(keys.iter().map(marks).collect::<Vec<_>>().join(" "))
    }

    fn with(config: serde_json::Value) -> Bindings {
        let mut bindings = Bindings::default();
        assert_eq!(bindings.apply(&config), Vec::<String>::new());
        bindings
    }

    #[test]
    fn a_key_is_pressed_with_cmd_and_one_the_mac_keeps_moves() {
        let bindings = Bindings::default();
        for (key, shown) in [
            ("M-d", "⌘D"),
            ("M-c", "⌃⌘C"),
            ("M-w", "⌃⌘W"),
            ("M-Tab", "⌃⌘⇥"),
            ("M-Space", "⌃⇧⌘Space"),
            ("C-M-d", "⌃⇧⌘D"),
            ("C-M-u", "⌃⌘U"),
            ("C-M-S-h", "⌃⇧⌘H"),
            ("M-H", "⇧⌘H"),
            ("M-=", "⌘="),
            ("M-Left", "⌘←"),
            ("S-F10", "⇧F10"),
            ("M-b d", "⌘B D"),
            ("M-b M-b", "⌘B ⌘B"),
        ] {
            assert_eq!(pressed(&bindings, key).as_deref(), Some(shown), "{key}");
        }
    }

    #[test]
    fn a_moved_key_passes_one_another_binding_holds() {
        let bindings = with(json!({ "root": { "C-M-c": "new-tab", "M-q": "zoom" } }));
        assert_eq!(pressed(&bindings, "C-M-c").as_deref(), Some("⌃⌘C"));
        assert_eq!(pressed(&bindings, "M-c").as_deref(), Some("⌃⇧⌘C"));
        // Ctrl-Cmd-q is kept too, so M-q moves twice.
        assert_eq!(pressed(&bindings, "M-q").as_deref(), Some("⌃⇧⌘Q"));
        // With nowhere left, it has no key, and never another's.
        let full = with(json!({ "root": { "C-M-c": "new-tab", "C-M-S-c": "zoom" } }));
        assert_eq!(pressed(&full, "M-c"), None);
        assert_eq!(pressed(&full, "C-M-S-c").as_deref(), Some("⌃⇧⌘C"));
        // Two that would land on one key: one of them has it.
        let two = with(json!({ "root": { "C-M-q": "new-tab", "M-q": "zoom" } }));
        assert_eq!(pressed(&two, "C-M-q").as_deref(), Some("⌃⇧⌘Q"));
        assert_eq!(pressed(&two, "M-q"), None);
    }

    #[test]
    fn a_kept_key_with_no_binding_moves_after_those_with_one() {
        let bindings = Bindings::default();
        assert_eq!(pressed(&bindings, "M-x").as_deref(), Some("⌃⌘X"));
        let bound = with(json!({ "root": { "C-M-x": "new-tab" } }));
        assert_eq!(pressed(&bound, "C-M-x").as_deref(), Some("⌃⌘X"));
        assert_eq!(pressed(&bound, "M-x").as_deref(), Some("⌃⇧⌘X"));
    }

    #[test]
    fn a_key_after_the_prefix_and_the_prefix_itself_move_too() {
        let bindings = with(json!({ "prefix-key": "M-x", "prefix": { "M-v": "zoom" } }));
        assert_eq!(pressed(&bindings, "M-x M-v").as_deref(), Some("⌃⌘X ⌃⌘V"));
    }

    #[test]
    fn the_table_undoes_the_rule_and_no_key_in_it_is_kept_or_twice() {
        let table = Pressed::new(&Bindings::default()).table();
        let key = |k: &str| Key::parse(k).unwrap();
        assert!(table.bound.contains(&(key("C-M-c"), key("M-c"))));
        assert!(table.bound.contains(&(key("M-d"), key("M-d"))));
        assert!(table.kept.contains(&key("M-Space")));
        let pressed: HashSet<Key> = table.bound.iter().map(|(p, _)| *p).collect();
        assert_eq!(pressed.len(), table.bound.len());
        assert!(table.kept.iter().all(|k| !pressed.contains(k)));
    }
}
