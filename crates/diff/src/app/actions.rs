//! The diff's actions in one table, each with its words, its keys and
//! where it works, as boards 201 to 210 ask: the keys the diff takes of
//! its own are found here (`bound`), each focus's footer names the keys
//! its row lists (`FOOTERS`), the box of every key (`?`, `F1`) and
//! mission control's Keys view list the table by group, and M-p reads it
//! too: each key that does something where the diff is now, by its words
//! (`Do::words`), with the diff's menu (palette.rs). A key is one press or a chord; the pairs left are Vim's own
//! (`gg`, `gd`, `gr`, the folds' `z`, `C-w`), which the table names
//! without taking.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Which part of the diff has the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// The Diff view's file list.
    List,
    /// A side of the Diff view's diff, where Vim's keys are.
    Side,
    /// The Story view's outline.
    Outline,
    /// The Story view's column, where Vim's keys are too.
    Column,
}

use Where::{Column, List, Outline, Side};

const ANYWHERE: &[Where] = &[List, Side, Outline, Column];

/// The box's groups, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Everywhere,
    FileList,
    ASide,
    StoryView,
    Copying,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::Everywhere,
        Group::FileList,
        Group::ASide,
        Group::StoryView,
        Group::Copying,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::Everywhere => "Everywhere",
            Group::FileList => "File list",
            Group::ASide => "A side of the diff",
            Group::StoryView => "Story view",
            Group::Copying => "Copying",
        }
    }
}

/// What a key of the table does; `Named` for one the box and the footers
/// name that the code of the place it works in does (moving, Vim's keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    ViewBefore,
    ViewAfter,
    ChapterBefore,
    ChapterAfter,
    Back,
    Forward,
    Menu,
    Keys,
    Refresh,
    Commits,
    Close,
    Definition,
}

impl Do {
    /// What it does, as M-p lists it ("Diff: The chapter after").
    pub fn words(self) -> &'static str {
        match self {
            Do::ViewBefore => "The view before",
            Do::ViewAfter => "The view after",
            Do::ChapterBefore => "The chapter before",
            Do::ChapterAfter => "The chapter after",
            Do::Back => "Back to before the jump",
            Do::Forward => "Forward again after going back",
            Do::Menu => "The diff's menu",
            Do::Keys => "Every key of the diff",
            Do::Refresh => "Read the change again",
            Do::Commits => "The branch's commits, one at a time",
            Do::Close => "Close the diff",
            Do::Definition => "Go to its definition",
        }
    }
}

/// A key: its code and the modifiers held with it (Shift aside for a
/// character, which the character already says).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bind {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

const fn key(c: char) -> Bind {
    Bind {
        code: KeyCode::Char(c),
        mods: KeyModifiers::NONE,
    }
}

const fn ctrl(c: char) -> Bind {
    Bind {
        code: KeyCode::Char(c),
        mods: KeyModifiers::CONTROL,
    }
}

const fn plain(code: KeyCode) -> Bind {
    Bind {
        code,
        mods: KeyModifiers::NONE,
    }
}

const fn shifted(code: KeyCode) -> Bind {
    Bind {
        code,
        mods: KeyModifiers::SHIFT,
    }
}

impl Bind {
    /// Whether `event` is this key.
    pub fn is(&self, event: &KeyEvent) -> bool {
        let mods = match event.code {
            KeyCode::Char(_) => event.modifiers - KeyModifiers::SHIFT,
            _ => event.modifiers,
        };
        event.code == self.code && mods == self.mods
    }

    /// The key as a key event, for pressing it.
    pub fn event(&self) -> KeyEvent {
        KeyEvent::new(self.code, self.mods)
    }

    /// The key as the box writes it: `[`, `^o`, `S-F10`.
    pub fn shown(&self) -> String {
        let code = match self.code {
            KeyCode::Char(c) => c.to_string(),
            KeyCode::F(n) => format!("F{n}"),
            KeyCode::Enter => "↵".into(),
            KeyCode::Esc => "esc".into(),
            KeyCode::Tab => "tab".into(),
            other => format!("{other:?}").to_lowercase(),
        };
        if self.mods.contains(KeyModifiers::CONTROL) {
            format!("^{code}")
        } else if self.mods.contains(KeyModifiers::SHIFT) {
            format!("S-{code}")
        } else {
            code
        }
    }
}

/// One row of the table: its keys as the box writes them, what they do,
/// its group, where it works, the keys the diff takes for it there, and
/// its id and words on a footer (`FOOTERS`).
pub struct Action {
    pub id: &'static str,
    pub keys: &'static str,
    pub words: &'static str,
    pub group: Group,
    pub works: &'static [Where],
    pub binds: &'static [(Bind, Do)],
    /// The keys and words a footer gives it, shorter than the box's.
    pub foot: (&'static str, &'static str),
}

const fn row(
    id: &'static str,
    group: Group,
    keys: &'static str,
    words: &'static str,
    works: &'static [Where],
    binds: &'static [(Bind, Do)],
    foot: (&'static str, &'static str),
) -> Action {
    Action {
        id,
        keys,
        words,
        group,
        works,
        binds,
        foot,
    }
}

use Group::{ASide, Copying, Everywhere, FileList, StoryView};

/// Every action of the diff, by group in the box's order.
pub const ACTIONS: &[Action] = &[
    row(
        "views",
        Everywhere,
        "{ }",
        "the view before, the one after: Story, Diff",
        ANYWHERE,
        &[(key('{'), Do::ViewBefore), (key('}'), Do::ViewAfter)],
        ("{ }", "view"),
    ),
    row(
        "chapters",
        Everywhere,
        "[ ]",
        "the chapter before, the one after",
        ANYWHERE,
        &[(key('['), Do::ChapterBefore), (key(']'), Do::ChapterAfter)],
        ("[ ]", "chapter"),
    ),
    row(
        "trail",
        Everywhere,
        "H L",
        "back to before a jump, and forward again",
        ANYWHERE,
        &[(key('H'), Do::Back), (key('L'), Do::Forward)],
        ("H L", "back · forward"),
    ),
    row(
        "back",
        Everywhere,
        "^o ^t",
        "back to before a jump (^] or gd, a pick from gr), as Vim's",
        ANYWHERE,
        &[(ctrl('o'), Do::Back), (ctrl('t'), Do::Back)],
        ("^o", "back"),
    ),
    row(
        "menu",
        Everywhere,
        "m",
        "the view's menu",
        &[List, Outline],
        &[(key('m'), Do::Menu)],
        ("m", "menu"),
    ),
    row(
        "view-menu",
        Everywhere,
        "m",
        "in a side and the column, the view's menu too (Vim's marks are left out)",
        &[Side, Column],
        &[(key('m'), Do::Menu)],
        ("m", "view actions"),
    ),
    row(
        "menu-anywhere",
        Everywhere,
        "S-F10",
        "the diff's menu, anywhere",
        ANYWHERE,
        &[(shifted(KeyCode::F(10)), Do::Menu)],
        ("S-F10", "menu"),
    ),
    row(
        "keys",
        Everywhere,
        "?",
        "this box (F1 in a side of the diff and the column)",
        &[List, Outline],
        &[(key('?'), Do::Keys)],
        ("?", "keys"),
    ),
    row(
        "keys-anywhere",
        Everywhere,
        "F1",
        "this box, anywhere",
        ANYWHERE,
        &[(plain(KeyCode::F(1)), Do::Keys)],
        ("F1", "keys"),
    ),
    row(
        "refresh",
        Everywhere,
        "R",
        "read the change again, edits since it opened included",
        ANYWHERE,
        &[(key('R'), Do::Refresh)],
        ("R", "refresh"),
    ),
    row(
        "commits",
        Everywhere,
        "c",
        "the branch's commits, one at a time (the menu steps them); c again goes back",
        ANYWHERE,
        &[(key('c'), Do::Commits)],
        ("c", "commits"),
    ),
    row(
        "windows",
        Everywhere,
        "C-w hjkl",
        "the list, a side, the outline or the column that way, else the pane there (M-arrows too)",
        ANYWHERE,
        &[],
        ("C-w", "window"),
    ),
    row(
        "close",
        Everywhere,
        "q",
        "close the diff",
        ANYWHERE,
        &[(key('q'), Do::Close)],
        ("q", "close"),
    ),
    row(
        "quit",
        Everywhere,
        "^c",
        "close the diff and go back to the pane",
        ANYWHERE,
        &[],
        ("^c", "close"),
    ),
    row(
        "list-move",
        FileList,
        "↑↓ j k",
        "move",
        &[List],
        &[],
        ("↑↓", "move"),
    ),
    row(
        "list-read",
        FileList,
        "↵",
        "read the file: its side of the diff has the keys",
        &[List],
        &[],
        ("↵", "read"),
    ),
    row(
        "filter",
        FileList,
        "/",
        "filter by path (!word leaves it out); ↵ keeps it, esc clears it",
        &[List],
        &[],
        ("/", "filter"),
    ),
    row(
        "scroll-file",
        FileList,
        "J K",
        "scroll the chosen file",
        &[List],
        &[],
        ("J K", "scroll"),
    ),
    row(
        "widen",
        FileList,
        "E",
        "widen the list, or narrow it again",
        &[List],
        &[],
        ("E", "widen"),
    ),
    row(
        "width",
        FileList,
        "C-M-S-h C-M-S-l",
        "narrow, widen the list, kept for the next diff (a drag of its edge too)",
        &[List],
        &[],
        ("C-M-S-h", "width"),
    ),
    row(
        "file-test",
        FileList,
        "t",
        "the test covering the chosen file (Go to its test in the menu too)",
        &[List],
        &[],
        ("t", "test"),
    ),
    row(
        "list-esc",
        FileList,
        "esc",
        "clear the filter kept; else the Story view at the chosen file's chapter",
        &[List],
        &[],
        ("esc", "story"),
    ),
    row(
        "sides",
        ASide,
        "←→",
        "between the old side and the new",
        &[Side],
        &[],
        ("←→", "sides"),
    ),
    row(
        "search",
        ASide,
        "/ ? n N",
        "Vim's search, back, the next",
        &[Side, Column],
        &[],
        ("/", "search"),
    ),
    row(
        "definition",
        ASide,
        "^] gd",
        "where a file of the diff defines the name under the cursor (the menu's Go to its definition)",
        &[Side, Column],
        // A terminal without the kitty keyboard protocol sends C-] as C-5.
        &[(ctrl(']'), Do::Definition), (ctrl('5'), Do::Definition)],
        ("^]", "definition"),
    ),
    row(
        "uses",
        ASide,
        "gr",
        "the name's uses across the diff's files (the menu's List its uses)",
        &[Side, Column],
        &[],
        ("gr", "uses"),
    ),
    row(
        "line-menu",
        ASide,
        "↵",
        "a line's menu: its test, its place copied, Paste into Claude's prompt (in a side, a fold opens; in the column, a habit's place opens in the code view)",
        &[Side, Column],
        &[],
        ("↵", "menu"),
    ),
    row(
        "folds",
        ASide,
        "za zo zc zR zM",
        "open or close the fold, open it, close it, every fold, none",
        &[Side],
        &[],
        ("zo", "fold"),
    ),
    row(
        "side-esc",
        ASide,
        "esc",
        "the file list",
        &[Side],
        &[],
        ("esc", "the list"),
    ),
    row(
        "vim",
        ASide,
        "w b e 0 ^ $ gg G M % * # …",
        "a reader's Vim, here and in the Story view's column: its motions and counts, C-d C-u C-f C-b, yy and y with a motion; nothing that edits, marks or records",
        &[Side, Column],
        &[],
        ("w b", "vim"),
    ),
    row(
        "outline-move",
        StoryView,
        "↑↓ j k",
        "the outline, or down the column",
        &[Outline, Column],
        &[],
        ("↑↓", "outline"),
    ),
    row(
        "outline-read",
        StoryView,
        "↵",
        "in the outline, read from there (a file left out: shown in Diff)",
        &[Outline],
        &[],
        ("↵", "read from here"),
    ),
    row(
        "scroll-column",
        StoryView,
        "J K",
        "scroll the column",
        &[Outline, Column],
        &[],
        ("J K", "scroll"),
    ),
    row(
        "chapter-test",
        StoryView,
        "t",
        "in the outline, the chosen chapter's test (Go to its test in the menu too)",
        &[Outline],
        &[],
        ("t", "test"),
    ),
    row(
        "outline-tab",
        StoryView,
        "tab",
        "from the outline, the column",
        &[Outline],
        &[],
        ("tab", "the column"),
    ),
    row(
        "column-tab",
        StoryView,
        "tab S-tab",
        "in the column, the next place a habit names, then the views (S-tab the one before)",
        &[Column],
        &[],
        ("tab", "views"),
    ),
    row(
        "column-esc",
        StoryView,
        "esc",
        "from the column, the outline",
        &[Column],
        &[],
        ("esc", "the outline"),
    ),
    row(
        "select",
        Copying,
        "v V",
        "select lines in the file list, a side or the column",
        &[List, Side, Column],
        &[],
        ("v", "select"),
    ),
    row(
        "copy",
        Copying,
        "y",
        "copy what is selected, in the list, a side or the column",
        &[List, Side, Column],
        &[],
        ("y", "copy"),
    ),
    row(
        "copies",
        Copying,
        "m S-F10",
        "the menu: Copy the story as Markdown, and in the Diff view Copy path:line and Copy a link on GitHub (in the column, Copy path:line); in the workspace, Paste into Claude's prompt, as M-c",
        ANYWHERE,
        &[],
        ("m", "copy"),
    ),
    row(
        "drag",
        Copying,
        "drag",
        "a drag of the mouse selects any text and copies it; a right click on it offers Copy and Paste into Claude's prompt",
        ANYWHERE,
        &[],
        ("drag", "copy"),
    ),
];

/// Each focus's footer: the rows it names, by id, in its order, the menu
/// key that works there among them, the box's key last (the workspace's
/// M-c after it).
pub const FOOTERS: &[(Where, &[&str])] = &[
    (
        List,
        &[
            "list-move",
            "list-read",
            "filter",
            "chapters",
            "menu",
            "keys",
        ],
    ),
    (
        Side,
        &[
            "search",
            "line-menu",
            "definition",
            "uses",
            "back",
            "side-esc",
            "view-menu",
            "keys-anywhere",
        ],
    ),
    (
        Outline,
        &[
            "outline-move",
            "outline-read",
            "chapters",
            "outline-tab",
            "menu",
            "keys",
        ],
    ),
    (
        Column,
        &[
            "chapters",
            "line-menu",
            "search",
            "column-tab",
            "view-menu",
            "keys-anywhere",
        ],
    ),
];

/// The keys of the cover while the story is told, for mission control's
/// Keys view: the cover is no focus, so the box never shows them.
pub const COVER: &[(&str, &str)] = &[
    ("esc q", "show the diff now, without waiting for the story"),
    ("t", "show Haiku's answer so far, or the chapters again"),
];

/// The action `event` is where `here` has the keys.
pub fn bound(event: &KeyEvent, here: Where) -> Option<Do> {
    ACTIONS
        .iter()
        .filter(|a| a.works.contains(&here))
        .flat_map(|a| a.binds.iter())
        .find(|(bind, _)| bind.is(event))
        .map(|(_, does)| *does)
}

/// The row of the table with id `id`.
pub fn by_id(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// The footer of the focus `here`: each row's keys and words.
pub fn footer(here: Where) -> Vec<(&'static str, &'static str)> {
    FOOTERS
        .iter()
        .find(|(w, _)| *w == here)
        .map(|(_, ids)| {
            ids.iter()
                .filter_map(|id| by_id(id))
                .map(|a| a.foot)
                .collect()
        })
        .unwrap_or_default()
}

/// The table's rows under each group, as the box and mission control's
/// Keys view list them: each row's keys and words.
pub fn groups() -> Vec<(Group, Vec<(&'static str, &'static str)>)> {
    Group::ALL
        .iter()
        .map(|g| {
            let rows = ACTIONS
                .iter()
                .filter(|a| a.group == *g)
                .map(|a| (a.keys, a.words))
                .collect();
            (*g, rows)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_id_is_once_and_every_footer_names_rows_that_work_there() {
        for (i, a) in ACTIONS.iter().enumerate() {
            assert!(
                ACTIONS[i + 1..].iter().all(|b| b.id != a.id),
                "{} twice",
                a.id
            );
        }
        for (here, ids) in FOOTERS {
            for id in *ids {
                let a = by_id(id).unwrap_or_else(|| panic!("no row {id}"));
                assert!(a.works.contains(here), "{id} doesn't work in {here:?}");
            }
        }
    }

    #[test]
    fn each_focus_s_footer_ends_with_its_menu_key_and_the_box_s() {
        let ends = |here| {
            let keys: Vec<&str> = footer(here).iter().map(|(k, _)| *k).collect();
            keys[keys.len() - 2..].to_vec()
        };
        assert_eq!(ends(List), ["m", "?"]);
        assert_eq!(ends(Outline), ["m", "?"]);
        assert_eq!(ends(Side), ["m", "F1"]);
        assert_eq!(ends(Column), ["m", "F1"]);
        assert_eq!(
            footer(List),
            [
                ("↑↓", "move"),
                ("↵", "read"),
                ("/", "filter"),
                ("[ ]", "chapter"),
                ("m", "menu"),
                ("?", "keys")
            ]
        );
    }

    #[test]
    fn a_key_is_bound_only_where_its_row_works() {
        let ev = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        // ? is Vim's search in a side and the column; m the view's menu
        // everywhere.
        assert_eq!(bound(&ev('?'), List), Some(Do::Keys));
        assert_eq!(bound(&ev('?'), Side), None);
        assert_eq!(bound(&ev('m'), Column), Some(Do::Menu));
        assert_eq!(bound(&ev('m'), Side), Some(Do::Menu));
        assert_eq!(bound(&ev('m'), Outline), Some(Do::Menu));
        let f1 = KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE);
        assert_eq!(bound(&f1, Side), Some(Do::Keys));
        // The brackets and braces everywhere, Shift or not.
        let brace = KeyEvent::new(KeyCode::Char('}'), KeyModifiers::SHIFT);
        assert_eq!(bound(&brace, Column), Some(Do::ViewAfter));
        assert_eq!(bound(&ev('['), Side), Some(Do::ChapterBefore));
        let def = KeyEvent::new(KeyCode::Char(']'), KeyModifiers::CONTROL);
        assert_eq!(bound(&def, Side), Some(Do::Definition));
        assert_eq!(bound(&def, List), None);
        let back = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL);
        assert_eq!(bound(&back, Side), Some(Do::Back));
        // Vim's d, r and t are left to it.
        for c in ['d', 'r', 't'] {
            assert_eq!(bound(&ev(c), Side), None);
        }
    }

    #[test]
    fn the_box_s_groups_are_in_order_each_with_rows() {
        let titles: Vec<&str> = groups().iter().map(|(g, _)| g.title()).collect();
        assert_eq!(
            titles,
            [
                "Everywhere",
                "File list",
                "A side of the diff",
                "Story view",
                "Copying"
            ]
        );
        assert!(groups().iter().all(|(_, rows)| !rows.is_empty()));
    }
}
