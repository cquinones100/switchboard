//! The M-p palette (tmux/palette.sh): every command with a description, by
//! its description, in a list to type in; picking one runs it, exactly as
//! its key does. The list is read from the bindings, not kept anywhere: each
//! action's note (`Action::note`, its words and `#tags`) is what the palette
//! shows, its keys in a column of their own, Shift spelled out (`M-S-L`), and
//! actions no key is bound to (`Action::palette_only`) are listed with none,
//! and so is a default key's action that keys.json unbinds or binds its key
//! over, so changing a default never takes a command out of the palette.
//!
//! With nothing typed, the six commands picked last come first, newest
//! first; the rest follow by description. As you type, the rows that match
//! are ordered by when each was last picked (`recent`, the last 200 picks,
//! each command once, newest first), the ones never picked after them by
//! how well each word typed fits a word of the row: 3 for the whole word, 2
//! for its start, 1 inside it (`rank`, palette.sh's `--rank`). Ahead of them
//! all comes a command picked after exactly what is typed now, by how often,
//! so a word always used for one command finds it first: what was typed
//! before each pick is kept (`queries`, the last 300) with the palette_learn
//! setting on, and with it off recency alone orders the matches (`order`).
//! Both files are under `~/.local/state/switchboard/palette/`, in a
//! directory only you can read, since what you type names your work.

use std::path::PathBuf;

use crate::mux::keys::{Action, Bindings};
use crate::usage::serve::PluginView;
use crate::{paths, util};

use super::picker::PickItem;

/// How many picks are kept, each command once, to order the matches by.
pub const RECENT_MAX: usize = 200;
/// How many of the recent picks lead the list with nothing typed.
pub const RECENT_SHOWN: usize = 6;
/// How many of what was typed before a pick are kept.
pub const QUERIES_MAX: usize = 300;

/// One command in the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub action: Action,
    /// What it does, in words.
    pub words: String,
    /// Its tags, `#panes #split`.
    pub tags: String,
    /// The keys bound to it, as tmux's notation writes them, root table
    /// first; the prefix's written after the prefix key.
    pub keys: Vec<String>,
}

impl Entry {
    pub fn item(&self) -> PickItem {
        PickItem {
            off: false,
            text: self.words.clone(),
            tags: self.tags.clone(),
            key: self
                .keys
                .iter()
                .map(|k| shown_key(k))
                .collect::<Vec<_>>()
                .join(" "),
            value: self.action.name(),
        }
    }

    /// What UX 2.0's palette shows under its list while this command is
    /// chosen (board 15): what it does, more on it (`Action::detail`), and
    /// its key, or where to bind one.
    pub fn preview(&self) -> String {
        let keys = self.item().key;
        let key = if keys.is_empty() {
            "No key: bind one in keys.json".to_string()
        } else {
            format!("Key: {keys}")
        };
        format!(
            "{}
{}
{key}",
            self.words,
            self.action.detail()
        )
    }
}

/// A key as the palette shows it: tmux spells Shift with a letter as the
/// capital (Option+Shift+J is `M-J`), which reads as Option+J, so the
/// capital is spelled `S-J` (palette.sh's `show_key`).
pub fn shown_key(keys: &str) -> String {
    keys.split(' ')
        .map(|token| {
            let last = token.rsplit('-').next().unwrap_or(token);
            if last.len() == 1 && last.as_bytes()[0].is_ascii_uppercase() {
                format!("{}S-{last}", &token[..token.len() - 1])
            } else {
                token.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every command the palette offers, by description: the bound actions
/// with a note and the actions with no key of their own, leaving out the
/// palette itself (picking it would only open it again) and a command
/// tagged `#github` or `#linear` while that service is off; and a
/// "Mission control: <view>" for each sidebar plugin's view in `plugins`
/// (the server's), by the title its plugin gives it now.
pub fn entries(
    bindings: &Bindings,
    github: bool,
    linear: bool,
    plugins: &[PluginView],
) -> Vec<Entry> {
    let mut by_action: Vec<Entry> = Vec::new();
    let mut add = |action: &Action, key: Option<String>, root: bool| {
        if *action == Action::Palette {
            return;
        }
        let Some((words, tags)) = action.palette_note() else {
            return;
        };
        let at = match by_action.iter().position(|e| e.action == *action) {
            Some(at) => at,
            None => {
                by_action.push(Entry {
                    action: action.clone(),
                    words,
                    tags,
                    keys: Vec::new(),
                });
                by_action.len() - 1
            }
        };
        if let Some(key) = key {
            // A key pressed alone is shown over one after the prefix.
            let entry = &mut by_action[at];
            if root {
                entry.keys.retain(|k| !k.contains(' '));
                entry.keys.push(key);
            } else if entry.keys.is_empty() || entry.keys.iter().all(|k| k.contains(' ')) {
                entry.keys.push(key);
            }
        }
    };
    let mut root: Vec<_> = bindings
        .root
        .iter()
        .map(|(k, a)| (k.notation(), a))
        .collect();
    root.sort_by(|a, b| a.0.cmp(&b.0));
    for (key, action) in &root {
        add(action, Some(key.clone()), true);
    }
    let prefix_key = bindings.prefix_key.notation();
    let mut prefix: Vec<_> = bindings
        .prefix
        .iter()
        .map(|(k, a)| (format!("{prefix_key} {}", k.notation()), a))
        .collect();
    prefix.sort_by(|a, b| a.0.cmp(&b.0));
    for (key, action) in &prefix {
        add(action, Some(key.clone()), false);
    }
    for action in Action::palette_only() {
        add(&action, None, false);
    }
    let defaults = Bindings::default();
    for action in defaults.root.values().chain(defaults.prefix.values()) {
        add(action, None, false);
    }
    by_action.extend(plugins.iter().map(|p| {
        let action = Action::part(&format!(
            "{}{}",
            crate::extras::commands::MISSION_PLUGIN,
            p.name
        ));
        let (_, tags) = action.palette_note().unwrap_or_default();
        Entry {
            words: format!("Mission control: {}, a sidebar plugin's view", p.title),
            action,
            tags,
            keys: Vec::new(),
        }
    }));
    // Left out while every service it is tagged with is off, as
    // `integrations::tagged_off` refuses it.
    let tagged = |tags: &str, tag: &str| tags.split(' ').any(|t| t == tag);
    by_action.retain(|e| {
        let services = [("#github", github), ("#linear", linear)]
            .into_iter()
            .filter(|(tag, _)| tagged(&e.tags, tag));
        let mut services = services.peekable();
        services.peek().is_none() || services.any(|(_, on)| on)
    });
    by_action.sort_by(|a, b| {
        (&a.words, &a.tags)
            .cmp(&(&b.words, &b.tags))
            .then_with(|| a.action.name().cmp(&b.action.name()))
    });
    by_action
}

/// Leaves out what serves developing Switchboard (M-p's "Restart
/// Switchboard on the latest main" and "Try this tab's branch") unless `from_clone`, the running build
/// having been made from Switchboard's clone (`dev::build_is_from_clone`):
/// a release build has no clone to build, `switchboard update` offering its
/// own restart.
pub fn for_this_build(entries: &mut Vec<Entry>, from_clone: bool) {
    if !from_clone {
        entries.retain(|e| !matches!(e.action, Action::Upgrade | Action::TryBranch));
    }
}

/// While autopilot works `note` (its path), its command's words say what
/// picking it does then: show the mode's board, whose `m` changes or stops
/// it, after the command's name, so typing the name still finds it. Its
/// action, tags and keys stay as they are, since the recent picks and its key
/// go by the action.
pub fn autopilot_on(entries: &mut [Entry], note: &str) {
    let work_note = Action::part(crate::autopilot::commands::WORK_NOTE_CONTINUOUSLY);
    for entry in entries.iter_mut().filter(|e| e.action == work_note) {
        entry.words = format!(
            "Autopilot: work a note: show its board for {} (m for its settings: its tabs at once, the most open, the spend and weekly limits, the branch it lands on, pause or stop)",
            crate::autopilot::mode::note_title(note)
        );
    }
}

/// What a command listed only while Notes is in front does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotesPick {
    /// Autopilot working the note, by its path (`Autopilot::work_note`).
    WorkNote(String),
    /// One of the app's own palette commands, by its words, run in the app
    /// (`run` on its socket).
    Run(String),
}

/// A command listed only while Notes is in front, ahead of the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotesEntry {
    pub item: PickItem,
    pub preview: String,
    pub pick: NotesPick,
}

/// The commands listed while Notes is in front, from what the app answered
/// (`front`): "Autopilot: work “<note>”" with a note shown and the
/// autopilot setting on, then the app's own commands, the checklist item's
/// first, each "Notes: <words>" with its key in Notes, with the
/// notes_palette setting on.
pub fn notes_entries(
    front: &crate::notes::socket::InFront,
    autopilot: bool,
    notes_palette: bool,
) -> Vec<NotesEntry> {
    let mut list = Vec::new();
    let note = front
        .note
        .as_ref()
        .filter(|n| autopilot && crate::notes::serve::in_notes(n));
    if let Some(note) = note {
        let words = format!(
            "Autopilot: work “{}”",
            crate::autopilot::mode::note_title(note)
        );
        list.push(NotesEntry {
            preview: format!(
                "{words}
Keeps tabs working through this note's checklist, the next opened as each lands. Already working it, its menu; working another note, asks whether to switch, keeping its counts, spend limit and landing; off, asks the repository first.
No key: Notes in front lists it"
            ),
            item: PickItem {
                off: false,
                text: words,
                tags: "#notes #autopilot".into(),
                key: String::new(),
                value: "notes:autopilot".into(),
            },
            pick: NotesPick::WorkNote(note.clone()),
        });
    }
    if notes_palette {
        list.extend(front.commands.iter().map(|c| {
            let words = format!("Notes: {}", c.name);
            let key = if c.key.is_empty() {
                "No key in Notes".to_string()
            } else {
                format!("Key in Notes: {}", c.key)
            };
            NotesEntry {
                preview: format!(
                    "{words}\nNotes' own command, run in Notes as its key would.\n{key}"
                ),
                item: PickItem {
                    off: false,
                    text: words,
                    tags: format!("#notes #{}", c.tag),
                    key: c.key.clone(),
                    value: format!("notes:{}", c.name),
                },
                pick: NotesPick::Run(c.name.clone()),
            }
        }));
    }
    list
}

/// The entries with the six picked last first, newest first; a pick of a
/// command listed only while Notes is in front, kept among the recent ones
/// to order the matches, takes none of the six.
pub fn recent_first(mut entries: Vec<Entry>, recent: &[String]) -> Vec<Entry> {
    let shown: Vec<&String> = recent
        .iter()
        .filter(|r| entries.iter().any(|e| e.action.name() == **r))
        .take(RECENT_SHOWN)
        .collect();
    let rank = |e: &Entry| {
        shown
            .iter()
            .position(|r| **r == e.action.name())
            .unwrap_or(usize::MAX)
    };
    // A stable sort keeps the rest by description.
    entries.sort_by_key(rank);
    entries
}

pub use switchboard_ui::rank::{normalize, rank};

/// Orders the rows that matched `query` (each its value and the text it is
/// matched on): a row picked after exactly this query first, by how often
/// (`picks`, what was typed before each pick and what was picked), then the
/// rest picked before by their place in `recent`, newest first, then the
/// ones never picked by how well they fit. Nothing typed keeps the list's
/// order.
pub fn order(
    query: &str,
    rows: &[(String, String)],
    recent: &[String],
    picks: &[(String, String)],
) -> Vec<usize> {
    let typed = normalize(query);
    if typed.is_empty() {
        return (0..rows.len()).collect();
    }
    let exact: Vec<(String, String)> = picks.iter().filter(|(q, _)| *q == typed).cloned().collect();
    let mut ordered = rank(query, rows, &exact);
    // A stable sort keeps rank's order among the exact picks and the rest.
    ordered.sort_by_key(|&i| {
        let value = rows[i].0.as_str();
        if exact.iter().any(|(_, v)| v == value) {
            0
        } else {
            recent
                .iter()
                .position(|r| r == value)
                .map_or(usize::MAX, |at| at + 1)
        }
    });
    ordered
}

fn dir() -> PathBuf {
    paths::state_dir().join("palette")
}

pub fn recent_file() -> PathBuf {
    dir().join("recent")
}

pub fn queries_file() -> PathBuf {
    dir().join("queries")
}

/// The actions picked last, newest first.
pub fn read_recent() -> Vec<String> {
    util::read_text(recent_file())
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// What was typed before each pick, and what was picked, oldest first.
pub fn read_queries() -> Vec<(String, String)> {
    util::read_text(queries_file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(q, v)| (q.to_string(), v.to_string()))
        .collect()
}

/// Keeps a pick: first among the recent ones, and, when `learn` and
/// something was typed, after what was typed.
pub fn remember(value: &str, query: &str, learn: bool) {
    let dir = dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let recent = picked_first(value, read_recent());
    let _ = util::write_atomic(recent_file(), format!("{}\n", recent.join("\n")));
    let typed = normalize(query);
    if learn && !typed.is_empty() {
        let mut queries = read_queries();
        queries.push((typed, value.to_string()));
        let skip = queries.len().saturating_sub(QUERIES_MAX);
        let text: String = queries[skip..]
            .iter()
            .map(|(q, v)| format!("{q}\t{v}\n"))
            .collect();
        let _ = util::write_atomic(queries_file(), text);
    }
}

/// The recent picks with `value` first and once, the oldest dropped past
/// `RECENT_MAX`.
fn picked_first(value: &str, recent: Vec<String>) -> Vec<String> {
    let mut kept = vec![value.to_string()];
    kept.extend(recent.into_iter().filter(|r| r != value));
    kept.truncate(RECENT_MAX);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::Direction;

    #[test]
    fn a_default_keys_action_stays_listed_when_keys_json_takes_its_key() {
        let mut bindings = Bindings::default();
        let read = Action::part(crate::views::commands::READ_LINK);
        bindings.apply(&serde_json::json!({"root": {"M-u": null}}));
        let all = entries(&bindings, true, true, &[]);
        let entry = all.iter().find(|e| e.action == read).unwrap();
        assert!(entry.keys.is_empty(), "{:?}", entry.keys);
        bindings.apply(&serde_json::json!({"root": {"M-u": "new-tab"}}));
        let all = entries(&bindings, true, true, &[]);
        assert!(all.iter().any(|e| e.action == read));
    }

    #[test]
    fn no_note_preview_is_listed() {
        let all = entries(&Bindings::default(), true, true, &[]);
        assert!(
            !all.iter().any(|e| e.words.contains("Preview a note")),
            "M-p lists no note preview"
        );
    }

    #[test]
    fn shift_is_spelled_out() {
        assert_eq!(shown_key("M-L"), "M-S-L");
        assert_eq!(shown_key("M-b d"), "M-b d");
        assert_eq!(shown_key("M-b W"), "M-b S-W");
        assert_eq!(shown_key("M-["), "M-[");
        assert_eq!(shown_key("M-S-Left"), "M-S-Left");
    }

    #[test]
    fn the_restart_and_the_try_are_listed_only_on_a_build_from_switchboard_s_clone() {
        let restart = |from_clone: bool| {
            let mut all = entries(&Bindings::default(), true, true, &[]);
            let before = all.len();
            for_this_build(&mut all, from_clone);
            (
                all.iter().any(|e| e.action == Action::Upgrade),
                all.iter().any(|e| e.action == Action::TryBranch),
                before - all.len(),
            )
        };
        assert_eq!(restart(true), (true, true, 0));
        assert_eq!(restart(false), (false, false, 2));
    }

    #[test]
    fn the_restart_is_found_by_its_name_and_by_its_old_one() {
        let all = entries(&Bindings::default(), true, true, &[]);
        let restart = all.iter().find(|e| e.action == Action::Upgrade).unwrap();
        assert_eq!(restart.words, "Restart Switchboard on the latest main");
        let hay = restart.item().haystack().to_lowercase();
        let words: Vec<&str> = hay
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        for typed in ["latest main", "build on disk"] {
            assert!(
                typed.split(' ').all(|t| words.contains(&t)),
                "{typed:?} in {hay:?}"
            );
        }
    }

    #[test]
    fn the_palette_hides_the_restarts_progress_with_no_key() {
        let all = entries(&Bindings::default(), true, true, &[]);
        let hide = all
            .iter()
            .find(|e| e.action == Action::HideBuildRow)
            .unwrap();
        assert_eq!(hide.words, "Hide the restart's progress");
    }

    #[test]
    fn the_palette_lists_each_command_once_with_its_keys() {
        let all = entries(&Bindings::default(), true, true, &[]);
        assert!(all.iter().all(|e| e.action != Action::Palette));
        let split = all
            .iter()
            .find(|e| e.action == Action::Split(Direction::Right))
            .unwrap();
        assert_eq!(split.words, "Split pane to the right");
        assert_eq!(split.tags, "#panes #split");
        assert_eq!(split.keys, vec!["M-L"], "the root key over the prefix's");
        assert_eq!(split.item().key, "M-S-L");
        let detach = all.iter().find(|e| e.action == Action::Detach).unwrap();
        assert_eq!(detach.keys, vec!["M-b d"]);
        let tips = all.iter().find(|e| e.action == Action::ResetTips).unwrap();
        assert!(tips.keys.is_empty(), "a command with no key of its own");
        assert_eq!(
            all.iter()
                .filter(|e| matches!(e.action, Action::SelectTab(_)))
                .count(),
            1,
            "one entry for M-1 to M-9"
        );
        let words: Vec<_> = all.iter().map(|e| e.words.clone()).collect();
        let mut sorted = words.clone();
        sorted.sort();
        assert_eq!(words, sorted, "by description");
    }

    #[test]
    fn every_command_previews_more_than_its_words_and_its_key() {
        let all = entries(&Bindings::default(), true, true, &[]);
        for e in &all {
            let detail = e.action.detail();
            assert!(!detail.is_empty(), "{} has no detail", e.action.name());
            assert_ne!(detail, e.words, "{} repeats its words", e.action.name());
        }
        let split = all
            .iter()
            .find(|e| e.action == Action::Split(Direction::Right))
            .unwrap();
        let preview = split.preview();
        let lines: Vec<&str> = preview.lines().collect();
        assert_eq!(lines[0], "Split pane to the right");
        assert_eq!(lines[2], "Key: M-S-L");
        let tips = all.iter().find(|e| e.action == Action::ResetTips).unwrap();
        assert!(tips.preview().ends_with("No key: bind one in keys.json"));
    }

    #[test]
    fn every_built_in_view_and_each_plugins_view_is_one_pick_away() {
        let plugin = PluginView {
            name: "deploys".into(),
            title: "Deploys".into(),
            sidebar: 0,
            loaded: true,
            data: Default::default(),
        };
        let all = entries(&Bindings::default(), true, true, &[plugin]);
        use crate::mission::ViewId;
        let mission = |id: ViewId| match id.plugin_name() {
            Some(name) => Action::part(&format!("mission-plugin:{name}")),
            None => Action::part(&format!("mission-{}", id.slug())),
        };
        for id in ViewId::BUILT_IN.iter().copied().filter(|v| v.shows()) {
            let entry = all.iter().find(|e| e.action == mission(id));
            assert!(entry.is_some(), "no entry for {}", id.title());
            assert!(entry.unwrap().tags.contains("#mission"));
        }
        let deploys = all
            .iter()
            .find(|e| e.action == mission(ViewId::plugin("deploys")))
            .unwrap();
        assert_eq!(
            deploys.words,
            "Mission control: Deploys, a sidebar plugin's view"
        );
        let words: Vec<_> = all.iter().map(|e| e.words.clone()).collect();
        let mut sorted = words.clone();
        sorted.sort();
        assert_eq!(words, sorted, "the plugin's in its place by description");
    }

    #[test]
    fn recent_picks_lead() {
        let all = entries(&Bindings::default(), true, true, &[]);
        let ordered = recent_first(all, &["zoom".into(), "detach".into()]);
        assert_eq!(ordered[0].action, Action::Zoom);
        assert_eq!(ordered[1].action, Action::Detach);
    }

    fn rows(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(v, t)| (v.to_string(), t.to_string()))
            .collect()
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn matches_go_by_last_use_then_never_used_ones_by_fit() {
        let list = rows(&[
            ("detach", "Detach the pane"),
            ("split", "Split pane to the right"),
            ("panes", "List panes"),
            ("zoom", "Zoom pane"),
        ]);
        let recent = strings(&["zoom", "detach"]);
        let values = |order: Vec<usize>| -> Vec<&str> {
            order.into_iter().map(|i| list[i].0.as_str()).collect()
        };
        assert_eq!(
            values(order("pane", &list, &recent, &[])),
            ["zoom", "detach", "split", "panes"],
            "zoom used after detach, then the whole word over its start"
        );
        assert_eq!(
            values(order("", &list, &recent, &[])),
            ["detach", "split", "panes", "zoom"],
            "nothing typed keeps the list's order"
        );
    }

    #[test]
    fn a_command_picked_after_exactly_what_is_typed_leads() {
        let list = rows(&[("detach", "Detach the pane"), ("zoom", "Zoom pane")]);
        let recent = strings(&["zoom", "detach"]);
        let picks = vec![
            ("pane".to_string(), "detach".to_string()),
            ("pan".to_string(), "zoom".to_string()),
        ];
        assert_eq!(order("Pane", &list, &recent, &picks), vec![0, 1]);
        assert_eq!(
            order("pa", &list, &recent, &picks),
            vec![1, 0],
            "a pick after longer words is only recency"
        );
    }

    #[test]
    fn two_hundred_picks_are_kept_and_six_lead_with_nothing_typed() {
        let mut recent = Vec::new();
        for n in 0..=RECENT_MAX {
            recent = picked_first(&n.to_string(), recent);
        }
        assert_eq!(recent.len(), 200);
        assert_eq!(recent[0], "200");
        assert!(!recent.contains(&"0".to_string()), "the oldest dropped");
        let again = picked_first("100", recent.clone());
        assert_eq!(
            (again.len(), again[0].as_str(), again[1].as_str()),
            (200, "100", "200"),
            "each command once"
        );

        let all = entries(&Bindings::default(), true, true, &[]);
        let names: Vec<String> = all.iter().map(|e| e.action.name()).collect();
        let picked: Vec<String> = names.iter().rev().take(10).cloned().collect();
        let ordered = recent_first(all, &picked);
        assert_eq!(
            ordered
                .iter()
                .take(6)
                .map(|e| e.action.name())
                .collect::<Vec<_>>(),
            picked[..6]
        );
        let rest: Vec<_> = ordered[6..].iter().map(|e| e.words.clone()).collect();
        let mut sorted = rest.clone();
        sorted.sort();
        assert_eq!(rest, sorted, "the seventh on in its place by description");

        let mut with_notes = picked.clone();
        with_notes.insert(1, "notes:Add an item".into());
        let ordered = recent_first(entries(&Bindings::default(), true, true, &[]), &with_notes);
        assert_eq!(
            ordered
                .iter()
                .take(6)
                .map(|e| e.action.name())
                .collect::<Vec<_>>(),
            picked[..6],
            "a Notes command's pick takes none of the six"
        );
    }

    #[test]
    fn autopilot_on_names_the_note_and_keeps_the_rest() {
        let work_note = Action::part(crate::autopilot::commands::WORK_NOTE_CONTINUOUSLY);
        let all = entries(&Bindings::default(), true, true, &[]);
        let before = all.iter().find(|e| e.action == work_note).unwrap();
        assert_eq!(before.words, work_note.about());

        let mut on = all.clone();
        autopilot_on(&mut on, "Work/Ship it.md");
        let entry = on.iter().find(|e| e.action == work_note).unwrap();
        assert!(
            entry.words.starts_with(
                "Autopilot: work a note: show its board for Ship it (m for its settings"
            ),
            "{}",
            entry.words
        );
        assert_eq!(
            (&entry.action, &entry.tags, &entry.keys, &entry.item().value),
            (
                &before.action,
                &before.tags,
                &before.keys,
                &before.item().value
            )
        );
        for (a, b) in all.iter().zip(&on) {
            if a.action != work_note {
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn notes_in_front_lists_autopilot_on_its_note_then_its_own_commands() {
        use crate::notes::socket::{InFront, Listed};
        let front = InFront {
            note: Some("Work/Plan.md".into()),
            commands: vec![Listed {
                name: "Add an item".into(),
                key: "ga".into(),
                tag: "note".into(),
            }],
        };
        let all = notes_entries(&front, true, true);
        let words: Vec<&str> = all.iter().map(|n| n.item.text.as_str()).collect();
        assert_eq!(words, ["Autopilot: work “Plan”", "Notes: Add an item"]);
        assert_eq!(all[0].pick, NotesPick::WorkNote("Work/Plan.md".into()));
        assert_eq!(all[1].pick, NotesPick::Run("Add an item".into()));
        assert_eq!(
            (all[1].item.key.as_str(), all[1].item.tags.as_str()),
            ("ga", "#notes #note")
        );
        assert_eq!(notes_entries(&front, false, true).len(), 1, "autopilot off");
        assert_eq!(
            notes_entries(&front, true, false).len(),
            1,
            "notes_palette off"
        );
        let listless = InFront {
            note: None,
            ..front
        };
        assert_eq!(
            notes_entries(&listless, true, false),
            Vec::new(),
            "no note shown"
        );
    }
}
