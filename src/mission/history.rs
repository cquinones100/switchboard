//! The Notifications view as a history (`sidebar::history`): every kept
//! notification, each carrying what it led to and whether the sidebar
//! still shows it, listed by where they come from (`grouped`, board 115):
//! a heading for each source (`sidebar::notices::group_of`) the cursor rests
//! on, the sources ordered by their newest notification and each one's
//! newest first, one of more than five split by its channel, repository or
//! routine under a dim sub-heading, and a folded one its heading alone.
//!
//! Its items keep the shape the view's menus read: a notification's id is
//! `<source>\t<id>` and its data its source's, with the history's own
//! under `notice` (`sidebar`, `led_to`, `kind`).

use std::borrow::{Borrow, Cow};
use std::collections::HashSet;

use serde_json::{Value, json};

use super::views;
use crate::items::Item;
use crate::sidebar::history::{Entry, Kind, Sidebar, kind_of};

/// What the bar counts: the notifications of the last seven days, and how
/// many the sidebar still shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub week: usize,
    pub shown: usize,
}

/// The part of the notifications naming none, apart from any named Other.
const OTHER: &str = "\u{0}other";

/// The prefix of a source's heading's id, and of a sub-heading's.
pub const GROUP: &str = "group:";
const PART: &str = "part:";

/// The source a row is the heading of, with grouping on.
pub fn group_heading(item: &Item) -> Option<&str> {
    // By its mark too, since a plugin's row may have any id.
    let rests = item.data.get("rests").and_then(Value::as_bool) == Some(true);
    item.id.strip_prefix(GROUP).filter(|_| rests)
}

/// How many notifications a list by source holds, a folded source's and
/// no sub-heading counted: the sum of its headings' counts; `None` for a
/// list with no source's heading, and for one under a filter, whose rows
/// are the ones it matched (none folded or split there).
pub fn held(items: &[Item]) -> Option<usize> {
    if items.iter().any(under_filter) {
        return None;
    }
    let counts: Vec<usize> = items
        .iter()
        .filter(|i| group_heading(i).is_some())
        .map(|i| i.data.get("count").and_then(Value::as_u64).unwrap_or(0) as usize)
        .collect();
    (!counts.is_empty()).then(|| counts.iter().fold(0usize, |a, c| a.saturating_add(*c)))
}

/// Whether a source's heading is folded.
pub fn folded(item: &Item) -> bool {
    item.data.get("folded").and_then(Value::as_bool) == Some(true)
}

/// Whether a source's heading is listed under a filter, which folds none.
pub fn under_filter(item: &Item) -> bool {
    item.data.get("whole").and_then(Value::as_bool) == Some(true)
}

/// Whether a row is a sub-heading within a source (a channel, a
/// repository), which the cursor passes over.
pub fn is_part(item: &Item) -> bool {
    item.id.starts_with(PART) && item.data.get("part").and_then(Value::as_bool) == Some(true)
}

/// The source a notification's row is listed under.
pub fn group_of_row(item: &Item) -> &'static str {
    let source = item.id.split_once('\t').map_or("", |(source, _)| source);
    crate::sidebar::notices::group_name(source)
}

/// Notifications (each id `<source>\t<id>`, as the view has them) by where
/// they come from: a heading per source with its count, the sources in the
/// order of their newest notification, each one's rows newest first. A
/// source in `folded` keeps its heading alone, and one of more than
/// `SPLIT_OVER` whose rows name two parts or more (`notices::part_of`) lists
/// them under a sub-heading each, those with none under Other. `whole` (a
/// filter's text is on) folds and splits nothing, so the filter finds every
/// row and leaves out the headings with none.
pub fn grouped(mut rows: Vec<Item>, folded: &HashSet<String>, whole: bool) -> Vec<Item> {
    rows.sort_by_key(|r| std::cmp::Reverse(r.time.unwrap_or(0)));
    let mut groups: Vec<(&'static str, Vec<Item>)> = Vec::new();
    for row in rows {
        let name = group_of_row(&row);
        match groups.iter_mut().find(|(g, _)| *g == name) {
            Some((_, list)) => list.push(row),
            None => groups.push((name, vec![row])),
        }
    }
    let mut out = Vec::new();
    for (name, mut list) in groups {
        let is_folded = !whole && folded.contains(name);
        let mut heading = views::header(name, name, list.len());
        heading.id = format!("{GROUP}{name}");
        heading.group = Some(name.to_string());
        heading.data["rests"] = json!(true);
        heading.data["folded"] = json!(is_folded);
        // A filter looks through every source, so none folds under one.
        heading.data["whole"] = json!(whole);
        // When its newest came, folded or not, for its menu.
        heading.data["newest"] = json!(list.first().and_then(|r| r.time));
        out.push(heading);
        if is_folded {
            continue;
        }
        for row in &mut list {
            row.group = Some(name.to_string());
        }
        if whole {
            out.extend(list);
            continue;
        }
        for (label, held) in split(list) {
            if let Some((key, label)) = label {
                let mut sub = Item::new(format!("{PART}{name}:{key}"), label);
                sub.group = Some(name.to_string());
                sub.data = json!({ "part": true, "count": held.len() });
                out.push(sub);
            }
            out.extend(held);
        }
    }
    out
}

/// A part of a source's rows: what it is split by and the sub-heading that
/// names it (none for rows left unsplit), and its rows.
type Part<T> = (Option<(String, String)>, Vec<T>);

/// A source's rows, newest first, by their channel, repository or routine
/// (`notices::part_of`) where there are more than `SPLIT_OVER` and two parts
/// or more are named, those naming none under Other, last; else as they are.
pub fn split<T: Borrow<Item>>(list: Vec<T>) -> Vec<Part<T>> {
    use crate::sidebar::notices::{SPLIT_OVER, part_label, part_name, part_of};
    let source_of = |row: &T| {
        let id = &row.borrow().id;
        id.split_once('\t').map_or("", |(s, _)| s).to_string()
    };
    let part = |row: &T| part_of(&source_of(row), row.borrow());
    let named: HashSet<String> = list.iter().filter_map(part).collect();
    if list.len() <= SPLIT_OVER || named.len() < 2 {
        return vec![(None, list)];
    }
    let mut parts: Vec<(String, Vec<T>)> = Vec::new();
    let mut other: Vec<T> = Vec::new();
    for row in list {
        match part(&row) {
            Some(name) => match parts.iter_mut().find(|(p, _)| *p == name) {
                Some((_, held)) => held.push(row),
                None => parts.push((name, vec![row])),
            },
            None => other.push(row),
        }
    }
    if !other.is_empty() {
        parts.push((OTHER.to_string(), other));
    }
    // Each part named as its newest row names it.
    let names: Vec<String> = parts
        .iter()
        .map(|(key, held)| {
            if key == OTHER {
                return "Other".to_string();
            }
            held.first()
                .and_then(|r| part_name(&source_of(r), r.borrow()))
                .unwrap_or_else(|| key.clone())
        })
        .collect();
    let all: Vec<&str> = names.iter().map(String::as_str).collect();
    parts
        .into_iter()
        .zip(&names)
        .map(|((key, held), called)| {
            let source = held.first().map(source_of).unwrap_or_default();
            let label = part_label(&source, called, &all);
            (Some((key, label)), held)
        })
        .collect()
}

/// A row's history: whether the sidebar shows it, what it led to, and its
/// kind's key; `None` for a day's heading or a fold.
pub fn notice_of(item: &Item) -> Option<(&str, &str)> {
    let n = item.data.get("notice")?;
    Some((
        n.get("sidebar").and_then(Value::as_str).unwrap_or(""),
        n.get("led_to").and_then(Value::as_str).unwrap_or(""),
    ))
}

/// Which occurrence of its notification a row is, by when it came.
pub fn occurrence_of(item: &Item) -> Option<i64> {
    item.data.pointer("/notice/at").and_then(Value::as_i64)
}

/// Between an item's id and its occurrence, in the id a frontend has it by.
const OCCURRED: char = '\u{1f}';

/// The id a frontend has a row by, no other row of its view's: a
/// notification's says which occurrence it is.
pub fn own_id(item: &Item) -> String {
    match occurrence_of(item) {
        Some(at) => format!("{}{OCCURRED}{at}", item.id),
        None => item.id.clone(),
    }
}

/// The item and the occurrence an `own_id` names.
pub fn item_of(own_id: &str) -> (&str, Option<i64>) {
    let parts = own_id.rsplit_once(OCCURRED);
    let named = parts.and_then(|(id, at)| Some((id, at.parse().ok()?)));
    named.map_or((own_id, None), |(id, at)| (id, Some(at)))
}

/// Whether the sidebar still shows a row's notification.
pub fn shown(item: &Item) -> bool {
    notice_of(item).is_some_and(|(s, _)| s == Sidebar::Shown.word())
}

/// The counts over the entries of the seven days up to `today`.
pub fn counts(entries: &[&Entry], today: jiff::civil::Date, tz: &jiff::tz::TimeZone) -> Counts {
    let mut c = Counts::default();
    let week_start = today
        .checked_sub(jiff::Span::new().days(6))
        .unwrap_or(today);
    for e in entries {
        if e.sidebar == Sidebar::Shown {
            c.shown += 1;
        }
        if date_of(e.at, tz).is_none_or(|d| d < week_start) {
            continue;
        }
        c.week += 1;
    }
    c
}

fn date_of(ms: i64, tz: &jiff::tz::TimeZone) -> Option<jiff::civil::Date> {
    jiff::Timestamp::from_millisecond(ms)
        .ok()
        .map(|t| t.to_zoned(tz.clone()).date())
}

/// A notification as the sidebar has it now, given its source's list: one
/// kept as shown that the source hasn't given since the server started (its
/// meeting over by then, its source off) has gone.
pub fn as_listed<'a>(e: &'a Entry, list: Option<&[Item]>) -> Cow<'a, Entry> {
    let is_listed = || list.is_some_and(|items| items.iter().any(|i| i.id == e.id));
    if e.sidebar != Sidebar::Shown || is_listed() {
        return Cow::Borrowed(e);
    }
    let mut gone = e.clone();
    gone.sidebar = Sidebar::Older;
    Cow::Owned(gone)
}

/// Whether a row's notification waits to be read: the sidebar still shows
/// it, or no history is kept, which lists only what the sidebar shows.
pub fn unread(item: &Item) -> bool {
    notice_of(item).is_none() || shown(item)
}

/// A notification as a folded source's heading counts it, by its id and
/// time alone: its words and data are never drawn there, so they aren't
/// copied.
pub fn folded_row_of(e: &Entry) -> Item {
    let mut item = Item::new(format!("{}\t{}", e.source, e.id), "");
    item.time = Some(e.at);
    item
}

/// A notification as the view's row.
pub fn row_of(e: &Entry) -> Item {
    let mut item = e.item.clone();
    item.id = format!("{}\t{}", e.source, e.id);
    item.time = Some(e.at);
    item.group = None;
    let notice = json!({
        "sidebar": e.sidebar.word(),
        "led_to": e.led_to.as_ref().map(|(w, _)| w.as_str()).unwrap_or(""),
        "kind": kind_of(&e.source).map_or(1, Kind::key),
        "at": e.at,
    });
    match item.data.as_object_mut() {
        Some(o) => {
            // A tab named by one the sidebar no longer shows may be gone,
            // its id given to another since (a restart), so it leads to none.
            if e.sidebar != Sidebar::Shown {
                o.remove("tab");
            }
            o.insert("notice".into(), notice);
        }
        None => item.data = json!({ "notice": notice }),
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTC: jiff::tz::TimeZone = jiff::tz::TimeZone::UTC;
    /// 2026-11-11T09:00:00Z, a Wednesday.
    const NOW: i64 = 1_794_387_600_000;
    const DAY: i64 = 86_400_000;

    fn today() -> jiff::civil::Date {
        jiff::civil::date(2026, 11, 11)
    }

    fn entry(source: &str, id: &str, at: i64, sidebar: Sidebar) -> Entry {
        Entry {
            source: source.into(),
            id: id.into(),
            at,
            item: Item::new(id, format!("{source} {id}")),
            sidebar,
            led_to: None,
            replaced: false,
        }
    }

    fn titles(rows: &[Item]) -> Vec<&str> {
        rows.iter().map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn one_its_source_no_longer_lists_is_not_unread() {
        let meeting = entry("meeting", "a", NOW, Sidebar::Shown);
        let listed = [Item::new("a", "")];
        assert!(unread(&row_of(&as_listed(&meeting, Some(&listed)))));
        assert!(!unread(&row_of(&as_listed(&meeting, Some(&[])))));
        assert!(!unread(&row_of(&as_listed(&meeting, None))));
        let read = entry("meeting", "a", NOW, Sidebar::Read);
        assert_eq!(as_listed(&read, None).sidebar, Sidebar::Read);
    }

    #[test]
    fn sources_are_headings_ordered_by_their_newest() {
        let old_slack = entry("slack", "a", NOW - 3 * DAY, Sidebar::Older);
        let landed = entry("landed", "b", NOW - DAY, Sidebar::Shown);
        let said = entry("autopilot", "c", NOW - 2 * DAY, Sidebar::Older);
        let meeting = entry("meeting", "d", NOW, Sidebar::Shown);
        let change = entry("calendar", "e", NOW - 4 * DAY, Sidebar::Older);
        let rows: Vec<Item> = [&old_slack, &landed, &said, &meeting, &change]
            .into_iter()
            .map(row_of)
            .collect();
        let out = grouped(rows.clone(), &HashSet::new(), false);
        assert_eq!(
            titles(&out),
            [
                "Calendar",
                "meeting d",
                "calendar e",
                "Autopilot",
                "landed b",
                "autopilot c",
                "Slack",
                "slack a",
            ]
        );
        assert_eq!(group_heading(&out[0]), Some("Calendar"));
        assert_eq!(out[0].data["count"], 2);
        assert!(views::is_header(&out[0]) && !views::passed_over(&out[0], false));
        assert_eq!(out[1].group.as_deref(), Some("Calendar"));
        assert_eq!(out[1].id, "meeting\td", "a row keeps the id its menu reads");
        // A folded source is its heading alone, until a filter looks through it.
        let folds: HashSet<String> = ["Autopilot".to_string()].into();
        let out = grouped(rows.clone(), &folds, false);
        assert_eq!(
            titles(&out),
            [
                "Calendar",
                "meeting d",
                "calendar e",
                "Autopilot",
                "Slack",
                "slack a"
            ]
        );
        assert!(folded(&out[3]) && !folded(&out[0]));
        assert_eq!(out[3].data["count"], 2);
        assert_eq!(grouped(rows, &folds, true).len(), 8);
    }

    #[test]
    fn a_source_of_more_than_five_is_split_by_channel() {
        let message = |id: &str, place: &str, back: i64| {
            let mut e = entry("slack", id, NOW - back, Sidebar::Shown);
            e.item.data = json!({ "where": place });
            row_of(&e)
        };
        let five: Vec<Item> = (0..5)
            .map(|i| message(&format!("m{i}"), "#general", i))
            .collect();
        let out = grouped(five.clone(), &HashSet::new(), false);
        assert_eq!(out.len(), 6, "five are listed as they are");
        let mut six = five;
        six.push(message("dm", "Ada", 2));
        let out = grouped(six.clone(), &HashSet::new(), false);
        assert_eq!(
            titles(&out),
            [
                "Slack", "#general", "slack m0", "slack m1", "slack m2", "slack m3", "slack m4",
                "Ada", "slack dm",
            ]
        );
        assert!(is_part(&out[1]) && views::passed_over(&out[1], false));
        assert_eq!(out[1].data["count"], 5);
        assert_eq!(out[7].data["count"], 1);
        // The view's count is its notifications', folded or not.
        assert_eq!(held(&out), Some(6));
        let folds: HashSet<String> = ["Slack".to_string()].into();
        assert_eq!(held(&grouped(six.clone(), &folds, false)), Some(6));
        assert_eq!(held(&[Item::new("part:release", "a plugin's row")]), None);
        assert_eq!(held(&grouped(six.clone(), &folds, true)), None);
        assert!(!is_part(&Item::new("part:release", "a plugin's row")));
        // One channel alone needs no sub-heading, nor does a filter's list.
        let one: Vec<Item> = (0..6)
            .map(|i| message(&format!("m{i}"), "#general", i))
            .collect();
        assert_eq!(grouped(one, &HashSet::new(), false).len(), 7);
        assert_eq!(grouped(six, &HashSet::new(), true).len(), 7);
        // A message naming none after the newest keeps the order newest
        // first, unsplit.
        let mut mixed: Vec<Item> = vec![message("a0", "#general", 0), message("x", "", 1)];
        mixed.extend((2..6).map(|i| message(&format!("a{i}"), "#general", i)));
        let out = grouped(mixed, &HashSet::new(), false);
        assert_eq!(out[2].title, "slack x", "{:?}", titles(&out));
        // One channel and a message naming none: no split either.
        let mut one: Vec<Item> = (0..5)
            .map(|i| message(&format!("m{i}"), "#general", i))
            .collect();
        one.push(message("x", "", 9));
        assert_eq!(grouped(one, &HashSet::new(), false).len(), 7);
    }

    #[test]
    fn a_fork_and_its_upstream_are_split_apart() {
        let pr = |id: &str, repo: &str, back: i64| {
            let mut e = entry("prs", id, NOW - back, Sidebar::Shown);
            e.item.data = json!({ "pr": { "number": 1, "repo": repo } });
            row_of(&e)
        };
        let mut rows: Vec<Item> = (0..3)
            .map(|i| pr(&format!("u{i}"), "team/app", i))
            .collect();
        rows.extend((0..3).map(|i| pr(&format!("f{i}"), "me/app", 10 + i)));
        let out = grouped(rows, &HashSet::new(), false);
        let parts: Vec<&str> = out
            .iter()
            .filter(|r| is_part(r))
            .map(|r| r.title.as_str())
            .collect();
        assert_eq!(parts, ["team/app", "me/app"]);
        // Alone of its name, a repository is named without its owner.
        let mut rows: Vec<Item> = (0..3)
            .map(|i| pr(&format!("u{i}"), "team/app", i))
            .collect();
        rows.extend((0..3).map(|i| pr(&format!("t{i}"), "team/tools", 10 + i)));
        let out = grouped(rows, &HashSet::new(), false);
        let parts: Vec<&str> = out
            .iter()
            .filter(|r| is_part(r))
            .map(|r| r.title.as_str())
            .collect();
        assert_eq!(parts, ["app", "tools"]);
    }

    #[test]
    fn a_landing_out_of_the_sidebar_names_no_tab() {
        let mut gone = entry("landed", "abc", NOW, Sidebar::Dismissed);
        gone.item.data = json!({ "tab": "@3", "plan": "" });
        let mut shown = entry("landed", "def", NOW - 1, Sidebar::Shown);
        shown.item.data = json!({ "tab": "@4" });
        assert!(row_of(&gone).data.get("tab").is_none());
        assert_eq!(row_of(&shown).data["tab"], "@4");
    }

    #[test]
    fn the_counts_are_the_weeks() {
        let a = entry("slack", "a", NOW, Sidebar::Shown);
        let b = entry("landed", "b", NOW - 2 * DAY, Sidebar::Older);
        let old = entry("slack", "c", NOW - 9 * DAY, Sidebar::Older);
        let c = counts(&[&a, &b, &old], today(), &UTC);
        assert_eq!((c.week, c.shown), (2, 1));
    }

    #[test]
    fn each_occurrence_of_a_notification_has_an_id_of_its_own() {
        let mut item = Item::new("prs\t7 failing".to_string(), "Checks failed");
        assert_eq!(item_of(&own_id(&item)), ("prs\t7 failing", None));
        item.data = json!({ "notice": { "at": 1700 } });
        let first = own_id(&item);
        assert_eq!(item_of(&first), ("prs\t7 failing", Some(1700)));
        item.data = json!({ "notice": { "at": 1800 } });
        assert_ne!(own_id(&item), first);
    }
}
