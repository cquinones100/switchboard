//! The keys as the macOS app takes them, by which key is its `M-`
//! (`mac_meta_key`, `Meta`). With Option, every key is pressed as in a
//! terminal and Cmd is macOS's. With Cmd (`M-d` is Cmd-d), Option types
//! letters, but some Cmd keys are macOS's or every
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
//! Keys here are written as everywhere else, `M-` as Alt, so a table of them
//! is compared with the bindings' as it is. The keys the Mac keeps with
//! Option (Cmd-Option-h and the rest) have no such writing: no binding can
//! land on one, and the app leaves every key with both to macOS.

use std::collections::{HashMap, HashSet};

use super::wire::{EdgeKey, Keys, Meta, Shortcut};
use crate::mux::Direction;
use crate::mux::input::{Key, KeyCode, Mods};
use crate::mux::keys::{Action, Bindings};
use crate::settings::{self, Key as Setting};
use crate::ui::palette;

/// The Cmd keys left to macOS and what every Mac app does with them.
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

impl Meta {
    /// Settings' choice, as last read.
    pub(super) fn chosen() -> Meta {
        settings::cached(Setting::MAC_META_KEY)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or(Meta::Option)
    }

    /// The `M-` keys that aren't the app's.
    fn kept(self) -> impl Iterator<Item = Key> {
        let kept: &[&str] = match self {
            Meta::Option => &[],
            Meta::Cmd => &KEPT,
        };
        kept.iter().filter_map(|k| Key::parse(k))
    }

    fn mark(self) -> char {
        match self {
            Meta::Option => '⌥',
            Meta::Cmd => '⌘',
        }
    }
}

/// What each bound or kept key is pressed as in the app; one with nowhere left to
/// move to isn't in it.
pub(super) struct Pressed {
    pub(super) meta: Meta,
    keys: HashMap<Key, Key>,
}

impl Pressed {
    pub(super) fn new(bindings: &Bindings, meta: Meta) -> Pressed {
        // The prefix's own keys too, one table for both, so a key is
        // pressed the same way after the prefix as alone.
        let bound: HashSet<Key> = bindings
            .root
            .keys()
            .chain(bindings.prefix.keys())
            .chain([&bindings.prefix_key])
            .map(Key::normalized)
            .collect();
        let kept: HashSet<Key> = meta.kept().collect();
        let (mut moving, staying): (Vec<Key>, Vec<Key>) =
            bound.iter().partition(|k| kept.contains(k));
        moving.sort_by_key(Key::notation);
        // The bindings' first, so none gives way to a key with none.
        moving.extend(meta.kept().filter(|k| !bound.contains(k)));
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
        Pressed {
            meta,
            keys: pressed,
        }
    }

    /// What the app needs to send the keys: the ones it leaves to macOS, and
    /// each bound key as it is pressed, with the key it is.
    pub(super) fn table(&self, bindings: &Bindings) -> Keys {
        let mut bound: Vec<(Key, Key)> = self.keys.iter().map(|(key, to)| (*to, *key)).collect();
        bound.sort_by_key(|(_, key)| key.notation());
        let edge = |(key, action): (&Key, &Action)| {
            let columns = match action {
                Action::Resize(Direction::Left, by) => -i32::from(*by),
                Action::Resize(Direction::Right, by) => i32::from(*by),
                _ => return None,
            };
            let key = key.normalized();
            Some(EdgeKey { key, columns })
        };
        let mut edges: Vec<EdgeKey> = bindings.root.iter().filter_map(edge).collect();
        edges.sort_by_key(|e| e.key.notation());
        Keys {
            edges,
            meta: self.meta,
            kept: self.meta.kept().collect(),
            bound,
            palette: self.shortcut(&palette::keys_of(bindings, &Action::Palette)),
            plain: {
                let root = bindings.root.keys().chain([&bindings.prefix_key]);
                let mut plain: Vec<Key> = root.filter(|k| !k.mods.alt).copied().collect();
                plain.sort_by_key(Key::notation);
                plain
            },
            starts: {
                let nav = Action::part(crate::extras::commands::PANE_NAV);
                let its = bindings.root.iter().filter(|(_, a)| **a == nav);
                let mut starts: Vec<Key> = its.map(|(k, _)| *k).collect();
                starts.sort_by_key(Key::notation);
                starts.push(bindings.prefix_key);
                starts
            },
            alone: bindings.root.keys().map(Key::normalized).collect(),
            tabs: (1..10)
                .map(|n| self.shortcut(&palette::keys_of(bindings, &Action::SelectTab(n))))
                .collect(),
        }
    }

    /// The first of the keys that can be pressed.
    pub(super) fn shortcut(&self, keys: &[String]) -> Shortcut {
        let pressed = keys.iter().find_map(|k| self.sequence(k));
        let pressed = pressed.unwrap_or_default();
        let marked = pressed.iter().map(|k| marks(k, self.meta));
        Shortcut {
            key: match pressed[..] {
                [key] => Some(key),
                _ => None,
            },
            written: marked.collect::<Vec<_>>().join(" "),
        }
    }

    /// Keys one after another (`M-b d`) as they are pressed, one no binding
    /// has as itself; `None` when one can't be pressed.
    pub(super) fn sequence(&self, notation: &str) -> Option<Vec<Key>> {
        notation
            .split(' ')
            .map(|k| {
                let key = Key::parse(k)?.normalized();
                let is_free = !self.meta.kept().any(|k| k == key);
                self.keys.get(&key).copied().or(is_free.then_some(key))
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

/// A key in the Mac's marks: `⌃⇧⌘Space`, or `⌃⌥⇧Space` with Option.
pub(super) fn marks(key: &Key, meta: Meta) -> String {
    let key = key.normalized();
    let is_capital = matches!(key.code, KeyCode::Char(c) if c.is_uppercase());
    let is_shifted = key.mods.shift || is_capital || key.code == KeyCode::BackTab;
    let mut out = String::new();
    let alt = (key.mods.alt, meta.mark());
    let shift = (is_shifted, '⇧');
    // macOS writes them in this order: ⌃⌥⇧⌘.
    let held = match meta {
        Meta::Option => [alt, shift],
        Meta::Cmd => [shift, alt],
    };
    for (is_held, mark) in std::iter::once((key.mods.ctrl, '⌃')).chain(held) {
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
        pressed_with(Meta::Cmd, bindings, key)
    }

    fn pressed_with(meta: Meta, bindings: &Bindings, key: &str) -> Option<String> {
        let keys = Pressed::new(bindings, meta).sequence(key)?;
        let marked = keys.iter().map(|k| marks(k, meta));
        Some(marked.collect::<Vec<_>>().join(" "))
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
    fn with_option_every_key_is_pressed_as_in_a_terminal() {
        let bindings = with(json!({ "root": { "C-M-c": "new-tab", "M-q": "zoom" } }));
        for (key, shown) in [
            ("M-d", "⌥D"),
            ("M-c", "⌥C"),
            ("M-w", "⌥W"),
            ("M-q", "⌥Q"),
            ("M-Space", "⌥Space"),
            ("C-M-c", "⌃⌥C"),
            ("C-M-S-h", "⌃⌥⇧H"),
            ("M-H", "⌥⇧H"),
            ("S-F10", "⇧F10"),
            ("M-b d", "⌥B D"),
        ] {
            let pressed = pressed_with(Meta::Option, &bindings, key);
            assert_eq!(pressed.as_deref(), Some(shown), "{key}");
        }
        let table = Pressed::new(&bindings, Meta::Option).table(&bindings);
        assert_eq!((table.meta, table.kept.len()), (Meta::Option, 0));
        assert!(!table.bound.is_empty());
        assert!(table.bound.iter().all(|(pressed, key)| pressed == key));
    }

    #[test]
    fn the_setting_is_option_by_default_and_this_computers_own() {
        let all = settings::schema();
        let own = all
            .iter()
            .find(|o| o.key == Setting::MAC_META_KEY.as_str())
            .unwrap();
        let read = |v: &serde_json::Value| serde_json::from_value::<Meta>(v.clone()).unwrap();
        assert_eq!(read(&own.default), Meta::Option);
        assert!(own.valid(&json!(Meta::Cmd)));
        assert!(settings::is_computer(Setting::MAC_META_KEY));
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
        let bindings = Bindings::default();
        let table = Pressed::new(&bindings, Meta::Cmd).table(&bindings);
        let key = |k: &str| Key::parse(k).unwrap();
        assert!(table.bound.contains(&(key("C-M-c"), key("M-c"))));
        assert!(table.bound.contains(&(key("M-d"), key("M-d"))));
        assert!(table.kept.contains(&key("M-Space")));
        assert_eq!(table.starts, [key("C-w"), key("M-b")]);
        assert!(table.alone.contains(&key("C-w")) && !table.alone.contains(&key("x")));
        let pressed: HashSet<Key> = table.bound.iter().map(|(p, _)| *p).collect();
        assert_eq!(pressed.len(), table.bound.len());
        assert!(table.kept.iter().all(|k| !pressed.contains(k)));
    }
}
