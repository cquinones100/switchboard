//! The Keys view as a frontend lists it: each item the key it is
//! (`BoundKey`), the diff's and Notes' own keys a group each, split by where
//! in the app they work, and how often each letter was pressed with Alt this
//! week, for a keyboard drawn as a heatmap. The counts are the ones last read
//! rather than the ones as of now, since each key pressed would otherwise
//! send the whole view again.

use std::collections::{BTreeMap, HashMap};

use switchboard_protocol::state as is;

use crate::items::Item;
use crate::mission::history;
use crate::mission::keymap;
use crate::mission::keys_view;
use crate::mission::views::{View, is_header};
use crate::mux::keys::Action;

/// The week's presses by their notation, none while they aren't counted.
type Counts<'a> = Option<&'a HashMap<String, u64>>;

fn small(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The app a group of an app's own keys is of, and where in it they work,
/// none for everywhere.
fn app_of(group: &str) -> (&str, Option<String>) {
    let place = |of: &str| {
        let mut letters = of.chars();
        let first = letters.next()?;
        Some(first.to_uppercase().chain(letters).collect())
    };
    let named = [("M-d", "Diff"), ("Notes", "Notes")];
    let found = named
        .into_iter()
        .find(|(start, _)| group.starts_with(start));
    match found {
        Some((_, app)) => (app, group.split_once(": ").and_then(|(_, of)| place(of))),
        None => (group, None),
    }
}

fn key_of(item: &Item, section: is::KeySection, counts: Counts<'_>) -> is::BoundKey {
    let app = keymap::app_of(item);
    let tags: Vec<String> = item
        .detail
        .split_whitespace()
        .map(|tag| tag.trim_start_matches('#').to_string())
        .collect();
    let part = match app {
        Some(app) => app_of(app).0.to_string(),
        None => tags.first().cloned().unwrap_or_else(|| "other".into()),
    };
    let action = keymap::action_of(item);
    let notations: Vec<&str> = item.data["keys"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|k| k.as_str())
        .collect();
    let keys = keymap::key_of(item).unwrap_or_default();
    // One row stands for the nine, where they are as they come.
    let is_all_nine = action == Some(Action::SelectTab(1))
        && keys == "M-1"
        && (1..=9).all(|n| notations.contains(&format!("M-{n}").as_str()));
    let mut letters: Vec<char> = keys_view::letters(item).collect();
    letters.sort_unstable();
    letters.dedup();
    let pressed = counts.filter(|_| keymap::counted(item)).map(|counts| {
        let counts = notations.iter().filter_map(|k| counts.get(*k));
        small(counts.sum())
    });
    let only = match (app, keymap::press_of(item)) {
        (Some(app), _) => Some(keymap::app_name(app)),
        (None, None) => Some("the diff".into()),
        (None, Some(_)) => None,
    };
    is::BoundKey {
        keys: if is_all_nine { "M-1 to M-9" } else { keys }.into(),
        about: action.map(|a| a.detail()).unwrap_or_default(),
        tags,
        part,
        section,
        letters,
        yours: keymap::yours_of(item),
        pressed,
        only,
    }
}

/// Gives the view's items their keys, and its groups their apps.
pub(super) fn tell(seen: &mut is::View, view: &View, counts: Counts<'_>) {
    let items = view.data.items.iter().filter(|item| !is_header(item));
    let held: HashMap<String, &Item> = items.map(|i| (history::own_id(i), i)).collect();
    let sections: HashMap<&str, is::KeySection> = view
        .data
        .items
        .iter()
        .filter(|item| is_header(item))
        .map(|item| {
            let section = match item.data["section"].as_str() {
                Some(keymap::APPS) => is::KeySection::Apps,
                Some(keymap::THROUGH) => is::KeySection::Palette,
                _ => is::KeySection::Workspace,
            };
            (keymap::group_of(item), section)
        })
        .collect();
    let mut groups: Vec<is::ItemGroup> = Vec::new();
    for group in seen.groups.drain(..) {
        let section = sections.get(group.title.as_str()).copied();
        let section = section.unwrap_or(is::KeySection::Workspace);
        let (title, place) = match section {
            is::KeySection::Apps => app_of(&group.title),
            _ => (group.title.as_str(), None),
        };
        let told = group.items.into_iter().map(|mut told| {
            let item = held.get(&told.id.0);
            told.key = item.map(|item| key_of(item, section, counts));
            told.part.clone_from(&place);
            told
        });
        match groups.last_mut().filter(|last| last.title == title) {
            Some(last) => last.items.extend(told),
            None => groups.push(is::ItemGroup {
                item: None,
                is_folded: false,
                title: title.to_string(),
                heading: None,
                items: told.collect(),
            }),
        }
    }
    let keys = groups.iter().flat_map(|g| &g.items);
    let yours = keys.filter(|i| i.key.as_ref().is_some_and(|k| k.yours));
    seen.line = match yours.count() {
        0 => "Every key and what it does".into(),
        n => format!("Every key and what it does · {n} of yours in keys.json"),
    };
    seen.groups = groups;
    let week = counts.map(|counts| {
        let heat = keymap::heat(counts).into_iter();
        heat.map(|(letter, n)| (letter, small(n)))
            .collect::<BTreeMap<char, u32>>()
    });
    seen.holds = Some(is::ViewHolds::Keys { week });
}

#[cfg(test)]
mod tests {
    use super::super::limits::Audience;
    use super::super::views::view_of;
    use super::*;
    use crate::items::ViewData;
    use crate::mission::keymap::Shown;
    use crate::mux::keys::Bindings;
    use serde_json::json;

    fn told(counts: Counts<'_>) -> is::View {
        let mut bindings = Bindings::default();
        bindings.apply(&json!({ "root": { "M-z": "new-tab" } }));
        let shown = Shown {
            github: true,
            linear: true,
            easy: false,
        };
        let view = View {
            id: keys_view::ID,
            title: "Keys".into(),
            data: ViewData {
                items: keymap::items(&bindings, shown, &HashMap::new()),
                ..ViewData::default()
            },
            loaded: true,
        };
        let mut seen = view_of(Audience::Full, &view, None, Vec::new(), &|_, _| Vec::new());
        tell(&mut seen, &view, counts);
        seen
    }

    fn all(seen: &is::View) -> Vec<(&is::Item, &is::BoundKey)> {
        let items = seen.groups.iter().flat_map(|g| &g.items);
        items.map(|i| (i, i.key.as_ref().unwrap())).collect()
    }

    #[test]
    fn each_app_is_one_group_split_by_where_its_keys_work() {
        let seen = told(None);
        let mut apps = seen.groups.iter().filter(|g| {
            let first = g.items[0].key.as_ref().unwrap();
            first.section == is::KeySection::Apps
        });
        let titles: Vec<&str> = apps.clone().map(|g| g.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Sidebar", "Mission control", "Boxes", "Diff", "Notes"]
        );
        let diff = apps.find(|g| g.title == "Diff").unwrap();
        assert_eq!(diff.items[0].part, None);
        assert!(
            diff.items
                .iter()
                .any(|i| i.part.as_deref() == Some("The file list"))
        );
        let first = diff.items[0].key.as_ref().unwrap();
        assert_eq!(first.only.as_deref(), Some("the diff"));
        assert_eq!(first.part, "Diff");
        let last = seen.groups.last().unwrap();
        let last = last.items[0].key.as_ref().unwrap();
        assert_eq!(last.section, is::KeySection::Palette);
    }

    #[test]
    fn a_key_says_its_letters_its_presses_and_whether_it_is_yours() {
        let presses = [("M-j", 5), ("M-J", 2), ("M-4", 3)];
        let counts = presses.map(|(k, n)| (k.to_string(), n)).into();
        let seen = told(Some(&counts));
        let keys = all(&seen);
        let of = |keys_: &str| keys.iter().find(|(_, k)| k.keys == keys_).unwrap().1;
        assert_eq!(of("M-j").letters, ['J']);
        assert_eq!(of("M-j").pressed, Some(5));
        assert_eq!(of("M-j").only, None);
        assert!(!of("M-j").about.is_empty());
        let nine = of("M-1 to M-9");
        assert_eq!((nine.letters.len(), nine.pressed), (9, Some(3)));
        let yours: Vec<_> = keys.iter().filter(|(_, k)| k.yours).collect();
        assert_eq!(yours.len(), 1);
        assert_eq!(yours[0].1.letters, ['Z']);
        assert_eq!(
            seen.line,
            "Every key and what it does · 1 of yours in keys.json"
        );
        let week = Some(BTreeMap::from([('4', 3), ('J', 7)]));
        assert_eq!(seen.holds, Some(is::ViewHolds::Keys { week }));
    }

    #[test]
    fn nothing_is_counted_with_habits_off() {
        let seen = told(None);
        assert!(all(&seen).iter().all(|(_, k)| k.pressed.is_none()));
        assert_eq!(seen.holds, Some(is::ViewHolds::Keys { week: None }));
    }
}
