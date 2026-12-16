//! A behavior map's history: the events Claude records as it works
//! (`switchboard behavior-map event`), each carrying the whole map as it
//! then stood, so any moment is drawn again exactly as it was and nothing
//! later leaks into an earlier one. They are appended, one JSON object a
//! line, to `history.jsonl` in the map's folder, which is
//! `.behaviour-map/` in the task's folder, or `.behaviour-map/prd-<n>/`
//! once the task has a PR (the Codex skill's layout, kept so a map moves
//! between the two). Nothing here stages or commits them: the top folder
//! gets a `.gitignore` of its own, so git passes over it, and nothing is
//! written through a link, so a checkout can't point the map at a file
//! elsewhere.
//!
//! An event is checked before anything is written: its kind is one of
//! `Kind`'s, it has a summary, every id it names is a node of its map,
//! and the map's edges, groups and current behavior name what is there.
//! One that isn't is refused with what was wrong, the history left as it
//! was. One that is gets the time and its sequence number, under a lock on
//! the file so two writers never take the same number.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The folder every map of a task's folder is under.
pub const ROOT: &str = ".behaviour-map";
/// The history's file in a map's folder.
pub const HISTORY: &str = "history.jsonl";
/// The most of a history read.
const READ_MAX: u64 = 64 << 20;

/// What happened at an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Added,
    Revised,
    Outcome,
    Current,
    Red,
    Green,
    Refactored,
    Verified,
    Question,
    Answered,
    Discovery,
    Deferred,
    Discarded,
    Stopped,
    Resumed,
    Finished,
}

/// How a behavior stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Untested,
    Red,
    Green,
    Question,
    Discovery,
    Deferred,
    Discarded,
}

impl Status {
    pub const ALL: [Status; 7] = [
        Status::Untested,
        Status::Red,
        Status::Green,
        Status::Question,
        Status::Discovery,
        Status::Deferred,
        Status::Discarded,
    ];

    /// How the legend and the list name it.
    pub fn word(self) -> &'static str {
        match self {
            Status::Untested => "untested",
            Status::Red => "red",
            Status::Green => "green",
            Status::Question => "question for you",
            Status::Discovery => "discovery",
            Status::Deferred => "deferred",
            Status::Discarded => "discarded",
        }
    }
}

/// Whether the work is going on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Active,
    Waiting,
    Finished,
    Stopped,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Active => "active",
            State::Waiting => "waiting on you",
            State::Finished => "finished",
            State::Stopped => "stopped",
        }
    }
}

/// A behavior: its short id, what it is, how it stands, the group it is
/// in, and what its details show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub status: Status,
    #[serde(default)]
    pub group: Option<String>,
    /// The concrete situations that show it.
    #[serde(default)]
    pub examples: Vec<String>,
    /// The test result last seen for it.
    #[serde(default)]
    pub result: String,
    /// Why it was revised, deferred or discarded.
    #[serde(default)]
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: String,
    pub label: String,
}

/// The whole map at a moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Map {
    pub outcome: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
    pub current: Option<String>,
    pub state: State,
}

impl Map {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

/// An event as Claude gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub kind: Kind,
    pub summary: String,
    pub affected: Vec<String>,
    pub map: Map,
}

/// An event as the history keeps it: its number from 1 and when it was
/// recorded, in milliseconds since the epoch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recorded {
    pub seq: u64,
    pub at: i64,
    pub kind: Kind,
    pub summary: String,
    pub affected: Vec<String>,
    pub map: Map,
}

/// An id Mermaid and the list can both take as it is.
fn good_id(id: &str) -> bool {
    // Starting with a letter or digit, as Mermaid reads an id.
    id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The event `text` holds, or what is wrong with it.
pub fn parse(text: &str) -> Result<Event, String> {
    let event: Event = serde_json::from_str(text.trim()).map_err(|e| e.to_string())?;
    check(&event)?;
    Ok(event)
}

/// What is wrong with an event, beyond its shape.
fn check(event: &Event) -> Result<(), String> {
    if event.summary.trim().is_empty() {
        return Err("summary is empty".into());
    }
    let map = &event.map;
    if map.outcome.trim().is_empty() {
        return Err("map.outcome is empty".into());
    }
    let mut groups = HashSet::new();
    for g in &map.groups {
        if !good_id(&g.id) {
            return Err(format!(
                "group id {:?} isn't 1 to 32 letters, digits, - or _, starting with a letter or digit",
                g.id
            ));
        }
        if !groups.insert(g.id.as_str()) {
            return Err(format!("group {} is listed twice", g.id));
        }
    }
    let mut nodes = HashSet::new();
    for n in &map.nodes {
        if !good_id(&n.id) {
            return Err(format!(
                "node id {:?} isn't 1 to 32 letters, digits, - or _, starting with a letter or digit",
                n.id
            ));
        }
        if groups.contains(n.id.as_str()) {
            return Err(format!("{} is both a node and a group", n.id));
        }
        if !nodes.insert(n.id.as_str()) {
            return Err(format!("node {} is listed twice", n.id));
        }
        if n.label.trim().is_empty() {
            return Err(format!("node {} has no label", n.id));
        }
        if let Some(g) = &n.group
            && !groups.contains(g.as_str())
        {
            return Err(format!("node {} is in group {g}, which isn't listed", n.id));
        }
    }
    for e in &map.edges {
        // A loop back to the same behavior, which the character diagram
        // can't draw, goes in its examples instead.
        if e.from == e.to {
            return Err(format!("edge {} -> {} goes back to itself", e.from, e.to));
        }
        for end in [&e.from, &e.to] {
            if !nodes.contains(end.as_str()) {
                return Err(format!("edge {} -> {} names no node {end}", e.from, e.to));
            }
        }
    }
    if let Some(current) = &map.current
        && !nodes.contains(current.as_str())
    {
        return Err(format!("map.current names no node {current}"));
    }
    for id in &event.affected {
        if !nodes.contains(id.as_str()) {
            return Err(format!("affected names no node {id}"));
        }
    }
    Ok(())
}

/// The map's folder for a task's folder `dir`: `prd-<pr>` when a PR is
/// named, else the folder whose history was written last, the top one or
/// a PR's, else the top one.
pub fn folder(dir: &Path, pr: Option<u64>) -> PathBuf {
    let root = dir.join(ROOT);
    if let Some(n) = pr {
        return root.join(format!("prd-{n}"));
    }
    // Only a history that is a file, never one reached through a link.
    let modified = |folder: &Path| {
        fs::symlink_metadata(folder.join(HISTORY))
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
    };
    if fs::symlink_metadata(&root).is_ok_and(|m| m.file_type().is_symlink()) {
        return root;
    }
    let mut newest = modified(&root).map(|at| (at, root.clone()));
    for entry in fs::read_dir(&root).into_iter().flatten().flatten() {
        let path = entry.path();
        let is_pr = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with("prd-"));
        let is_link = entry.file_type().is_ok_and(|t| t.is_symlink());
        if !is_pr || is_link {
            continue;
        }
        if let Some(at) = modified(&path)
            && newest.as_ref().is_none_or(|(best, _)| at > *best)
        {
            newest = Some((at, path));
        }
    }
    newest.map_or(root, |(_, path)| path)
}

/// Where an event for a task's folder `dir` is written: `prd-<pr>` when a
/// PR is named, else the top folder, never another task's PR map that
/// `folder` would find for reading.
pub fn write_folder(dir: &Path, pr: Option<u64>) -> PathBuf {
    let root = dir.join(ROOT);
    pr.map_or(root.clone(), |n| root.join(format!("prd-{n}")))
}

/// Refused when `path` or a folder above it up to the map's top folder is
/// a link (`path` alone when it isn't under one).
fn no_links(path: &Path) -> Result<(), String> {
    let under_root = path.ancestors().any(|p| p.ends_with(ROOT));
    for p in path
        .ancestors()
        .take(if under_root { usize::MAX } else { 1 })
    {
        if fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!(
                "{} is a link: nothing is recorded through one",
                p.display()
            ));
        }
        if p.ends_with(ROOT) {
            break;
        }
    }
    Ok(())
}

/// Every event of the history at `file`, in order; a line that isn't one
/// (cut short by a crash) is passed over.
pub fn read(file: &Path) -> Vec<Recorded> {
    records(&text_of(file)).collect()
}

/// Whether `read` finds any event in the history at `file`, the lines after
/// the first one left unread.
pub fn has_event(file: &Path) -> bool {
    records(&text_of(file)).next().is_some()
}

/// The text of the history at `file`, empty when it can't be read.
fn text_of(file: &Path) -> String {
    // Never through a link, never anything but a file, and no more than
    // `READ_MAX`, so a checkout can't hand the view something that never
    // ends.
    if no_links(file).is_err() {
        return String::new();
    }
    let Ok(f) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file)
    else {
        return String::new();
    };
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return String::new();
    }
    let mut text = String::new();
    if f.take(READ_MAX).read_to_string(&mut text).is_err() {
        return String::new();
    }
    text
}

/// The events of a history's text: each record checked as an event is,
/// since a checkout's history is anyone's words, then kept only when
/// numbered after the one before it.
fn records(text: &str) -> impl Iterator<Item = Recorded> {
    let mut last = 0;
    text.lines()
        .filter_map(|l| serde_json::from_str::<Recorded>(l).ok())
        .filter(|r| {
            check(&Event {
                kind: r.kind,
                summary: r.summary.clone(),
                affected: r.affected.clone(),
                map: r.map.clone(),
            })
            .is_ok()
        })
        .filter(move |r| {
            let in_order = r.seq > last;
            last = last.max(r.seq);
            in_order
        })
}

/// `event` appended to the history at `file`, numbered after the last one
/// and stamped `at`; the folder is made when it isn't there, the map's top
/// folder ignoring itself, so git sees no untracked file and a check for a
/// clean tree (a review, a squash) passes, the repository's own ignore rules
/// left alone.
pub fn append(file: &Path, event: Event, at: i64) -> Result<Recorded, String> {
    if let Some(parent) = file.parent() {
        no_links(parent)?;
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        no_links(parent)?;
        if let Some(root) = parent.ancestors().find(|a| a.ends_with(ROOT)) {
            let ignore = root.join(".gitignore");
            // Made only where nothing is, never through a link, and taken
            // away when it couldn't be written whole.
            if let Ok(mut made) = OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&ignore)
                && made.write_all(b"*\n").is_err()
            {
                let _ = fs::remove_file(&ignore);
            }
        }
    }
    let mut f = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(file)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    match f.metadata() {
        Ok(m) if !m.is_file() => return Err(format!("{} isn't a file", file.display())),
        Ok(_) => {}
        Err(e) => return Err(format!("{}: {e}", file.display())),
    }
    // Held until `f` closes.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(format!(
            "{}: {}",
            file.display(),
            std::io::Error::last_os_error()
        ));
    }
    let full = || {
        format!(
            "{} is full, at {} MiB: move it aside to start another",
            file.display(),
            READ_MAX >> 20
        )
    };
    if f.metadata().is_ok_and(|m| m.len() >= READ_MAX) {
        return Err(full());
    }
    let mut text = String::new();
    (&mut f)
        .take(READ_MAX)
        .read_to_string(&mut text)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let last = records(&text).last().map_or(0, |r| r.seq);
    let recorded = Recorded {
        seq: last
            .checked_add(1)
            .ok_or("the history's numbers have run out")?,
        at,
        kind: event.kind,
        summary: event.summary,
        affected: event.affected,
        map: event.map,
    };
    let mut line = serde_json::to_string(&recorded).map_err(|e| e.to_string())?;
    // After a line cut short, on a line of its own.
    if !text.is_empty() && !text.ends_with('\n') {
        line.insert(0, '\n');
    }
    line.push('\n');
    // Checked under the lock, the new line counted, so the view can read
    // every event taken.
    if (text.len() + line.len()) as u64 > READ_MAX {
        return Err(full());
    }
    f.write_all(line.as_bytes())
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(recorded)
}

/// What changed at event `i` of `history`: the behaviors it names, those
/// new since the event before, and those that changed in any way;
/// and whether the outcome changed.
pub fn changed_at(history: &[Recorded], i: usize) -> (HashSet<String>, bool) {
    let Some(now) = history.get(i) else {
        return (HashSet::new(), false);
    };
    let before = i.checked_sub(1).and_then(|b| history.get(b));
    let mut ids: HashSet<String> = now.affected.iter().cloned().collect();
    for n in &now.map.nodes {
        let was = before.and_then(|b| b.map.node(&n.id));
        if was != Some(n) {
            ids.insert(n.id.clone());
        }
    }
    // Those whose edges or group's label changed.
    let edges = |map: &Map, id: &str| -> HashSet<(String, String, String)> {
        map.edges
            .iter()
            .filter(|e| e.from == id || e.to == id)
            .map(|e| (e.from.clone(), e.to.clone(), e.label.clone()))
            .collect()
    };
    let group = |map: &Map, n: &Node| -> Option<String> {
        let id = n.group.as_deref()?;
        map.groups
            .iter()
            .find(|g| g.id == id)
            .map(|g| g.label.clone())
    };
    if let Some(b) = before {
        for n in &now.map.nodes {
            let moved = b.map.node(&n.id).is_some_and(|was| {
                edges(&b.map, &n.id) != edges(&now.map, &n.id)
                    || group(&b.map, was) != group(&now.map, n)
            });
            if moved {
                ids.insert(n.id.clone());
            }
        }
    }
    // The current behavior before and after, when it moved.
    if let Some(b) = before
        && b.map.current != now.map.current
    {
        ids.extend(b.map.current.iter().chain(&now.map.current).cloned());
    }
    // Those taken out of the map changed too.
    for n in before.map_or(&[][..], |b| &b.map.nodes[..]) {
        if now.map.node(&n.id).is_none() {
            ids.insert(n.id.clone());
        }
    }
    let outcome = before.is_some_and(|b| b.map.outcome != now.map.outcome);
    (ids, outcome)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of the test's own, made empty.
    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sb-behavior-map-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(crate) fn event(kind: &str, nodes: &[(&str, &str)], current: Option<&str>) -> String {
        let nodes: Vec<_> = nodes
            .iter()
            .map(|(id, status)| serde_json::json!({"id": id, "label": format!("Behavior {id}"), "status": status}))
            .collect();
        serde_json::json!({
            "kind": kind,
            "summary": format!("{kind} happened"),
            "affected": [],
            "map": {
                "outcome": "Import keeps every record",
                "nodes": nodes,
                "edges": [],
                "groups": [],
                "current": current,
                "state": "active",
            }
        })
        .to_string()
    }

    #[test]
    fn the_map_s_folder_ignores_itself() {
        let dir = scratch("ignore");
        for pr in [None, Some(7)] {
            let file = folder(&dir, pr).join(HISTORY);
            append(
                &file,
                parse(&event("added", &[("B1", "untested")], None)).unwrap(),
                1,
            )
            .unwrap();
        }
        assert_eq!(
            fs::read_to_string(dir.join(ROOT).join(".gitignore")).unwrap(),
            "*\n"
        );
        assert!(!dir.join(ROOT).join("prd-7/.gitignore").exists());
    }

    #[test]
    fn a_behavior_taken_out_changed_at_that_event() {
        let h: Vec<Recorded> = [
            event("added", &[("B1", "red"), ("B2", "red")], None),
            event("discarded", &[("B1", "red")], None),
        ]
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let e = parse(e).unwrap();
            Recorded {
                seq: i as u64 + 1,
                at: 0,
                kind: e.kind,
                summary: e.summary,
                affected: e.affected,
                map: e.map,
            }
        })
        .collect();
        assert!(changed_at(&h, 1).0.contains("B2"));
    }

    #[test]
    fn an_edge_changed_changes_both_its_ends() {
        let mut later: serde_json::Value = serde_json::from_str(&event(
            "added",
            &[("B1", "red"), ("B2", "red"), ("B3", "red")],
            None,
        ))
        .unwrap();
        later["map"]["edges"] = serde_json::json!([{"from": "B1", "to": "B2"}]);
        let h: Vec<Recorded> = [
            event(
                "added",
                &[("B1", "red"), ("B2", "red"), ("B3", "red")],
                None,
            ),
            later.to_string(),
        ]
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let e = parse(e).unwrap();
            Recorded {
                seq: i as u64 + 1,
                at: 0,
                kind: e.kind,
                summary: e.summary,
                affected: e.affected,
                map: e.map,
            }
        })
        .collect();
        let (changed, _) = changed_at(&h, 1);
        assert!(
            changed.contains("B1") && changed.contains("B2"),
            "{changed:?}"
        );
        assert!(!changed.contains("B3"), "{changed:?}");
    }

    #[test]
    fn a_record_that_isn_t_a_valid_event_is_passed_over() {
        let dir = scratch("read-invalid");
        let file = dir.join(HISTORY);
        append(
            &file,
            parse(&event("added", &[("B1", "red")], None)).unwrap(),
            1,
        )
        .unwrap();
        let mut bad: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        bad["seq"] = serde_json::json!(2);
        bad["map"]["nodes"][0]["id"] = serde_json::json!("-x\n```");
        fs::write(
            &file,
            format!("{}{bad}\n", fs::read_to_string(&file).unwrap()),
        )
        .unwrap();
        assert_eq!(read(&file).len(), 1);
        assert!(parse(&event("added", &[("-B1", "red")], None)).is_err());
    }

    #[test]
    fn a_history_that_is_a_link_is_read_as_none() {
        let dir = scratch("read-link");
        let real = dir.join("real.jsonl");
        append(
            &real,
            parse(&event("added", &[("B1", "red")], None)).unwrap(),
            1,
        )
        .unwrap();
        assert_eq!(read(&real).len(), 1);
        std::os::unix::fs::symlink(&real, dir.join(HISTORY)).unwrap();
        assert!(read(&dir.join(HISTORY)).is_empty());
    }

    #[test]
    fn nothing_is_recorded_through_a_link() {
        let dir = scratch("link");
        let outside = dir.join("outside.txt");
        fs::write(&outside, "mine\n").unwrap();
        let task = dir.join("task");
        fs::create_dir_all(task.join(ROOT)).unwrap();
        std::os::unix::fs::symlink(&outside, task.join(ROOT).join(HISTORY)).unwrap();
        let event = || parse(&event("added", &[("B1", "untested")], None)).unwrap();
        assert!(append(&write_folder(&task, None).join(HISTORY), event(), 1).is_err());
        fs::create_dir_all(dir.join("elsewhere")).unwrap();
        let linked = dir.join("linked");
        fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), linked.join(ROOT)).unwrap();
        let said = append(&write_folder(&linked, Some(3)).join(HISTORY), event(), 1).unwrap_err();
        assert!(said.contains("is a link"), "{said}");
        assert_eq!(fs::read_to_string(&outside).unwrap(), "mine\n");
        assert!(
            fs::read_dir(dir.join("elsewhere"))
                .unwrap()
                .next()
                .is_none()
        );
    }

    #[test]
    fn an_event_without_a_pr_goes_to_the_task_s_own_history() {
        let dir = scratch("write-folder");
        let old = write_folder(&dir, Some(4)).join(HISTORY);
        append(
            &old,
            parse(&event("added", &[("B1", "green")], None)).unwrap(),
            1,
        )
        .unwrap();
        assert_eq!(folder(&dir, None), dir.join(ROOT).join("prd-4"));
        assert_eq!(write_folder(&dir, None), dir.join(ROOT));
    }

    #[test]
    fn an_event_is_checked_against_its_schema() {
        assert!(parse(&event("added", &[("B1", "untested")], Some("B1"))).is_ok());
        let wrong = [
            (
                event("shouted", &[("B1", "untested")], None),
                "unknown variant",
            ),
            (event("added", &[("B1", "blue")], None), "unknown variant"),
            (
                event("added", &[("B1", "red")], Some("B2")),
                "map.current names no node B2",
            ),
            (
                event("added", &[("B1", "red"), ("B1", "green")], None),
                "listed twice",
            ),
            (event("added", &[("B 1", "red")], None), "isn't 1 to 32"),
            ("not json".to_string(), "expected"),
            (
                r#"{"kind":"added","summary":"x","affected":[]}"#.to_string(),
                "missing field `map`",
            ),
        ];
        for (text, why) in wrong {
            let err = parse(&text).unwrap_err();
            assert!(err.contains(why), "{text}: {err}");
        }
        let mut v: serde_json::Value =
            serde_json::from_str(&event("added", &[("B1", "red")], None)).unwrap();
        v["map"]["edges"] = serde_json::json!([{"from": "B1", "to": "B9"}]);
        assert!(
            parse(&v.to_string())
                .unwrap_err()
                .contains("names no node B9")
        );
        v["map"]["edges"] = serde_json::json!([]);
        v["extra"] = serde_json::json!(1);
        assert!(parse(&v.to_string()).unwrap_err().contains("unknown field"));
    }

    #[test]
    fn events_are_numbered_in_order_and_read_back() {
        let dir = scratch("history-0");
        let file = dir.as_path().join("deep/history.jsonl");
        for (i, kind) in ["added", "red", "green"].iter().enumerate() {
            let e = parse(&event(kind, &[("B1", "untested")], None)).unwrap();
            let r = append(&file, e, 1000 + i as i64).unwrap();
            assert_eq!(r.seq, i as u64 + 1);
        }
        let read = read(&file);
        assert_eq!(read.len(), 3);
        assert_eq!(read[2].kind, Kind::Green);
        assert_eq!(read[2].at, 1002);
    }

    #[test]
    fn the_folder_is_the_pr_s_when_named_else_the_newest() {
        let dir = scratch("history-1");
        let root = dir.as_path().join(ROOT);
        assert_eq!(folder(dir.as_path(), None), root);
        assert_eq!(folder(dir.as_path(), Some(7)), root.join("prd-7"));
        let e = || parse(&event("added", &[("B1", "untested")], None)).unwrap();
        append(&root.join(HISTORY), e(), 1).unwrap();
        assert_eq!(folder(dir.as_path(), None), root);
        std::thread::sleep(std::time::Duration::from_millis(20));
        append(&root.join("prd-7").join(HISTORY), e(), 2).unwrap();
        assert_eq!(folder(dir.as_path(), None), root.join("prd-7"));
    }

    #[test]
    fn what_changed_at_an_event_is_what_is_new_or_moved() {
        let at = |kind: &str, nodes: &[(&str, &str)], seq: u64| {
            let e = parse(&event(kind, nodes, None)).unwrap();
            Recorded {
                seq,
                at: 0,
                kind: e.kind,
                summary: e.summary,
                affected: e.affected,
                map: e.map,
            }
        };
        let history = vec![
            at("added", &[("B1", "untested")], 1),
            at("red", &[("B1", "red")], 2),
            at("discovery", &[("B1", "red"), ("B2", "discovery")], 3),
        ];
        let ids = |i| {
            let mut v: Vec<_> = changed_at(&history, i).0.into_iter().collect();
            v.sort();
            v
        };
        assert_eq!(ids(0), ["B1"]);
        assert_eq!(ids(1), ["B1"]);
        assert_eq!(ids(2), ["B2"]);
    }
}
