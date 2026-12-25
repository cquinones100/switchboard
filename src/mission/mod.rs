//! Mission control (M-Space): every tab as a card with its latest Claude
//! turn, in stages by what needs you, and every view the sidebar daemon
//! drew beside them (lib/sidebar/daemon.js's mission client, render.js's
//! `missionLines`, views.js), now an overlay the server draws over a
//! client's whole screen, from the same model the sidebar draws from, so the
//! two never disagree about a tab.
//!
//! Its own keys only move about: h j k l, g G, numbers, `[` `]` between
//! views, Tab and Shift-Tab moving focus, `v` to go to a
//! view by name, `/` to filter, `?` for its keys, Esc and q to close, M-w
//! closing it whatever is open over it, and a few views' own that move or
//! show (the Calendar's `h` `l` a day back or forward, the Work map's
//! `z` fold, `i` a narrow screen's pane, the Slack view's `p` play).
//! No view acts on an item by a key of its own: everything that acts on
//! what is chosen is in the menu Enter opens on it, in every view, what
//! Enter did before it first, and what acts on the view (what it does over
//! all it shows, a kind of
//! notification, a sort, a scope, a day, several views at once with
//! `grid`, this view's settings) in the menu `m` opens. Each is a box over
//! the view; an option that takes a moment shows a box with a
//! spinner until it is done. A click takes what it lands on, the wheel
//! moves, and the mouse lights what a click would
//! press.
//!
//! The overlay (`Mission`) holds only what one client is doing with it (the
//! view, the cursor, the filter, the focus) and a snapshot of what it shows,
//! which the server takes again before a draw or a key once anything has
//! changed since (`serve`), so drawing is a plain function of the snapshot
//! (`render`), and the keys are handled with the whole server at hand.
//! Each view is a module of its own (`mission_view::MissionView`, listed in
//! `mission_view::all`), which `render`, `serve` and `choices` ask rather
//! than name it; the Tabs view, place 0 with no `ViewId`, is `tabs_view`.
//!
//! - `mission_view`: the trait every view implements, and the list of them.
//! - `tabs_view`: the Tabs view, every tab as a card, the shelf under them.
//! - `notifications_view`, `work_map_view`, `reminders`, `inbox_view`,
//!   `ci_view`, `landing_view`, `board_view` (the PR and ticket boards),
//!   `settings_view` and `keys_view`: those views; the Calendar, Slack,
//!   Usage, Resources, Reopen, Routines and Autopilot views are in their
//!   parts' modules (`day`, `usage`, `routines`, `autopilot`).
//! - `settings_edit`: what changing a row of the Settings view does.
//! - `views`: a view's data and what the views share (the Work map's rows,
//!   the Settings rows, the filter).
//! - `pane_search`: M-j's picker finding tabs by what their panes show.
//! - `left`: what a view was left with, which its place on the trail
//!   brings back (M-Tab, M-{, M-}).
//! - `keymap`: the Keys view, every key Switchboard binds (M-/).
//! - `keys_view`: the Keys view as a board: the groups, the
//!   keyboard as a heatmap of the week's presses, the chosen key, the
//!   group's table.
//! - `view_acts`: what a view's `m` menu does over all it shows (every
//!   merged tab closed, every Slack message shown dismissed, every PR read
//!   again, a ticket shaped).
//! - `find_key`: the Find a key box the Keys view's `m` menu opens: a
//!   key pressed comes up with what it does.
//! - `render`: the screen, as lines, and where a click lands.
//! - `hand_off`: the "Send to" picker an item is handed to a tab's Claude
//!   from, and Claude asked which tab a Slack message belongs in.
//! - `slack_board`: the Slack view as UX 2.0's board, a column of sections
//!   as Slack's sidebar lists them, the chosen one's messages and the
//!   chosen message's thread beside it.
//! - `calendar`: the Calendar view drawn as a day, hours down the side,
//!   the chosen event beside it with who is going as photos.
//! - `history`: the Notifications view as a history by day.
//! - `inbox_view`: the Inbox as a board: the notifications
//!   by day with who acted's photos, the chosen one in its ticket beside.
//! - `nav`: the list of its groups and views, in the
//!   sidebar's place or a column of its own.
//! - `grid`: several views at once, picked from a view's `m` menu
//!   (`views_box`).
//! - `views_box`: the "Views at once" box a view's `m` menu opens.
//! - `choices`: what the menu Enter opens offers, as data.
//! - `answer`: answering a tab's prompt, as the phone app does.
//! - `ask`: a line to type in a box.
//! - `busy`: the box an option shows while it works.
//! - `remind`: a tab's reminder (remind.sh).
//! - `reminders`: the Reminders view, every tab's reminder on a month.
//! - `reply_box`: the Slack view's reply box (board 108).
//! - `remind_box`: the reminder's box (board 34): when, what
//!   for, and the reminder set now.
//! - `settings_view`: the Settings view as a board: the
//!   categories and your files at the left, the category in front's
//!   options with their switches beside them.
//! - `described`: what mission control shows as data, for the window a
//!   native client draws it in.
//! - `diagrams`: the Mermaid diagrams of the description beside the PR and
//!   ticket boards, drawn as pictures off the server's task and kept.
//! - `serve`: the server's side: opening it, its keys and mouse, the menus,
//!   the reminders said once.

pub mod answer;
pub mod ask;
pub mod board_view;
pub mod busy;
pub mod calendar;
pub mod choices;
pub mod ci_view;
mod close_merged;
pub mod described;
pub mod diagrams;
pub mod find_key;
pub mod grid;
pub mod hand_off;
pub mod history;
pub(crate) mod in_place;
pub mod inbox_view;
pub mod keymap;
pub mod keys_view;
pub mod landing_view;
pub mod left;
pub mod mission_view;
pub mod nav;
pub mod notifications_view;
pub mod page;
pub mod pane_search;
pub mod remind;
pub mod remind_box;
pub mod reminders;
pub mod render;

pub mod reply_box;
pub mod serve;
pub mod settings_edit;
pub mod settings_view;
pub mod slack_board;
pub mod slack_told;
pub mod summary;
pub mod tab_card;
pub mod tabs_view;
pub mod text_box;

pub mod view_acts;
pub mod view_text;
pub mod views;
pub mod views_box;
pub mod work_map_view;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use ratatui::buffer::Buffer;

use crate::day::calendar::{CalEvent, Rsvp};
use crate::items::Item;
use crate::mux::input::{Key, Mouse};
use crate::mux::server::ClientId;
use crate::mux::{PaneId, TabId};
use crate::sidebar::model::{Rules, TabModel};
use crate::ui::menu::Filter;
use crate::ui::{Look, Overlay, Step, Theme};

pub(crate) use ci_view::with_check;
pub(crate) use close_merged::NONE_LEFT;
pub use notifications_view::NoticeLook;
pub(crate) use serve::Notice;
pub use serve::Opening;
pub(crate) use serve::TabMenuFrom;
pub(crate) use serve::{Finish, Ran};
pub use views::{Group, Revived, Scope, View, ViewId, Worktree};

/// Where Tab has put the focus: a group's name or a view's
/// in the bar, the filter, the chosen item, or easy mode's × (render.js's
/// `FOCUS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Group(Group),
    View(usize),
    Filter,
    Item,
    Close,
    /// A keycap that presses its key (the Calendar's chosen event's).
    Key(Key),
}

/// What a click on a part of the screen means, and what the mouse is over:
/// a group's name, a view's name, the filter, a card or a row (by its place in the view;
/// -1 is a line above the cards), a button on a row that opens its menu
/// (the Autopilot heading's), or easy mode's ×.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Group(Group),
    View(usize),
    Filter,
    Index(isize),
    Menu(isize),
    Close,
    /// A row of the pane beside a board, which the wheel scrolls; it holds
    /// the most the pane's first line shown can be, for `J` and the wheel
    /// to stop at its end.
    Side(usize),
    /// The left edge of the pane beside a board, on one of its rows, with
    /// the pane's width: a drag moves it, resizing the pane.
    SideEdge(usize),
    /// A row of the scroll bar of the pane beside a board: the row, the
    /// pane's height and its lines in all; a press pages the pane toward
    /// it, a drag moves the pane with it.
    PaneBar {
        row: usize,
        body: usize,
        total: usize,
    },
    /// A failed check's line under its PR in the CI view: the PR's place
    /// in the view and the check's among its failed ones.
    Check(isize, usize),
    /// A key named in the footer, which a click presses.
    Key(Key),
    /// A category of the Settings board, by the place of its first row,
    /// which a click chooses without changing it.
    Category(isize),
    /// Part `n` of a row (a blocked card's after line on the Autopilot
    /// board), which a click acts on at once.
    Part(isize, usize),
    /// A row chosen by a click elsewhere (a group in the Keys board's
    /// panel, a key of its keyboard), which a second click never presses.
    Choose(isize),
    /// A picture or video in the Slack board's thread, by its place among
    /// the thread's files, which a click shows as `p` does.
    Picture(usize),
    /// A day of the Reminders view's month, or a month ahead by its first
    /// day, which a click chooses.
    Day(jiff::civil::Date),
    /// A view shown at once with others but without the focus, by its
    /// place in the grid, which a click gives the focus.
    Cell(usize),
    /// The pane beside drawn in the list's place (a narrow Slack's thread,
    /// the Inbox's ticket, Reopen's or Routines' detail held by `i`), so it
    /// previews nothing shown (`Mission::without_keys`). Its box is empty
    /// (`HitBox::in_place`), so no click or hover lands on it.
    InPlace,
    /// How the board laid out what C-d and C-u page through; its box is
    /// empty (`page::mark`), so nothing lands on it.
    Paged(page::Paged),
}

/// Where a click on the screen lands: row `y`, columns `x0` to `x1`
/// (inclusive), counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitBox {
    pub y: u16,
    pub x0: u16,
    pub x1: u16,
    pub spot: Spot,
}

impl HitBox {
    /// The mark that the pane beside is drawn in the list's place from row
    /// `y`, at the view's first column so a grid's cell keeps it, and
    /// empty (`x1` before `x0`) so nothing lands on it.
    pub fn in_place(y: usize) -> HitBox {
        HitBox {
            y: y as u16,
            x0: 1,
            x1: 0,
            spot: Spot::InPlace,
        }
    }
}

/// A view's name being typed after `v`, and the view it names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Jump {
    pub text: String,
    pub matched: Option<usize>,
}

/// What mission control shows, as the server last put it together: the
/// tabs (narrowed by the filter) and the views after them (each as this
/// client sees it), with what drawing them depends on.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub tabs: Vec<TabModel>,
    pub views: Vec<View>,
    pub rules: Rules,
    pub theme: Theme,
    /// The keys the pane resize actions are bound to left and right
    /// (`side_keys`), which the footer names beside a board's pane; empty
    /// with neither bound.
    pub side_keys: String,
    /// Easy mode's × at the bar's right end.
    pub close: bool,
    pub now_secs: i64,
    /// The time zone the Calendar's day is drawn in.
    pub tz: jiff::tz::TimeZone,
    /// The spinner's frame.
    pub frame: usize,
    /// Each tab's screen as its cards show it: the last lines
    /// of its Claude's pane (else its active one) and its branch.
    pub screens: HashMap<TabId, Screen>,
    /// The line of the note worked continuously, leading the tabs while
    /// the mode is on (src/autopilot); the cursor's -1 is on it.
    pub pilot: Option<crate::autopilot::Summary>,
    /// Every tab, whatever the filter leaves of `tabs`, for finding the tab
    /// a PR is open in (`Mission::pr_tab`).
    pub all_tabs: Vec<TabModel>,
    /// The repository the session's sidebar is filtered to, by its name,
    /// which the Tabs view follows: its other repositories' tabs folded
    /// under Other repos.
    pub repo_filter: Option<String>,
    /// The client's terminal draws the kit's half circles (crates/ui/src/kit.rs).
    pub caps: bool,
    /// The terminal's cell in pixels where the description beside a board
    /// draws its diagrams as pictures: the client draws the server's images
    /// (by kitty's protocol or sixel, src/mux/graphics.rs) and Settings'
    /// `view_images` is on. `None` keeps them text.
    pub cell: Option<(u16, u16)>,
    /// The diagrams ready to draw there, by their key in the layout
    /// (`diagrams`).
    pub diagrams: HashMap<String, diagrams::Ready>,
    /// Why each diagram that couldn't be drawn wasn't, by its key in the
    /// layout, said under its text there.
    pub not_drawn: HashMap<String, String>,
    /// The Notifications view's counts, while it shows the history; `None`
    /// when it shows the sidebar's notifications as they are.
    pub notice_counts: Option<history::Counts>,
    /// The photos of the people the view in front draws, those loaded
    /// (`render::people`).
    pub photos: HashMap<crate::photos::Who, Arc<image::RgbaImage>>,
    /// The Calendar's next working day after the day it shows.
    pub calendar_next: Option<crate::day::calendar::NextDay>,
    /// The note items that name the Calendar's chosen event, or what it
    /// names, once read (`calendar::notes_naming`).
    pub calendar_notes: Vec<calendar::NoteLine>,
    /// The Inbox's chosen notification's ticket as last read, or
    /// `{"error": why}`; `None` until it is (`inbox_view`).
    pub inbox_ticket: Option<serde_json::Value>,
    /// The newest commit naming each of the Inbox's tickets.
    pub inbox_links: HashMap<String, crate::sources::inbox::Commit>,
    /// The Slack view's chosen message's thread, once read.
    pub slack_thread: Option<crate::day::slack_thread::Thread>,
    /// The Slack files' pictures read and decoded, by file ID.
    pub slack_pictures: HashMap<String, diagrams::Ready>,
    /// What the Slack workspace's own emoji the Slack board shows are,
    /// those loaded, by name (`SlackEmojis::slack_emoji`).
    pub slack_emoji: HashMap<String, crate::day::slack_emoji::Custom>,
    /// Today's Calendar and the Tickets, unfiltered, for the Slack board's
    /// From your work.
    pub slack_work: Vec<views::View>,
    /// Why the chosen Slack thread couldn't be read, when it couldn't.
    pub slack_thread_failed: Option<String>,
    /// Its files that couldn't be read, by ID.
    pub slack_files_failed: HashMap<String, String>,
    /// Its files kept on this computer, by ID.
    pub slack_files_kept: std::collections::HashSet<String>,
    /// The Reopen view's chosen row's last screen, once read.
    pub reopen_shot: Option<Arc<crate::usage::shots::Shot>>,
}

impl Default for Snapshot {
    fn default() -> Snapshot {
        Snapshot {
            tabs: Vec::new(),
            views: Vec::new(),
            rules: Rules {
                now_ms: 0,
                reminders: true,
                build_failing: true,
                waits: true,
            },
            theme: Theme::DARK,
            side_keys: String::new(),
            close: false,
            now_secs: 0,
            tz: jiff::tz::TimeZone::UTC,
            frame: 0,
            screens: HashMap::new(),
            pilot: None,
            all_tabs: Vec::new(),
            repo_filter: None,
            caps: false,
            cell: None,
            diagrams: HashMap::new(),
            not_drawn: HashMap::new(),
            notice_counts: None,
            photos: HashMap::new(),
            calendar_next: None,
            calendar_notes: Vec::new(),
            inbox_ticket: None,
            inbox_links: HashMap::new(),
            slack_thread: None,
            slack_pictures: HashMap::new(),
            slack_emoji: HashMap::new(),
            slack_work: Vec::new(),
            slack_thread_failed: None,
            slack_files_failed: Default::default(),
            slack_files_kept: Default::default(),
            reopen_shot: None,
        }
    }
}

/// A pane's screen as styled lines, shared between the server's cache and
/// the snapshots that show it.
pub type Lines = Arc<[Vec<ratatui::text::Span<'static>>]>;

/// What a UX 2.0 card shows of a tab's pane: its screen's lines in the
/// pane's own colors, and the branch its directory is on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub lines: Lines,
    pub branch: Option<String>,
    /// The options a waiting Claude shows, numbered from 1 (a permission
    /// prompt's are Claude Code's own).
    pub options: Vec<String>,
    /// The question over those options, as the screen shows it.
    pub question: String,
    /// The options the screen shows more of than their label, by number.
    pub more: Vec<u32>,
}

/// One client's mission control.
pub struct Mission {
    /// The view in front: 0 the tabs, else `snap.views[view - 1]`.
    pub view: usize,
    /// The chosen card or row, by its place in the view.
    pub cursor: isize,
    pub filter: Option<Filter>,
    pub jump: Option<Jump>,
    pub focus: Option<Focus>,
    pub hover: Option<Spot>,
    /// M-j's and M-o's picker: the Work map scoped to the open tabs, or
    /// the Reopen view, a filter typing, Enter opening the chosen row's
    /// menu and Esc closing.
    pub scope: Option<Scope>,
    pub picker: bool,
    /// Which of the Work map's repositories are folded, and which show
    /// their merged work.
    pub folds: views::Folds,
    /// The Usage board shows this week rather than today (`w`).
    pub usage_week: bool,
    /// What the last action did, in the footer until the next key.
    pub note: Option<String>,
    pub snap: Snapshot,
    /// The server's count of changes (`MissionState::changes`) when the
    /// snapshot was put together: while it is the same, the snapshot
    /// stands, and a draw or a key needs only the panes' screens and the
    /// spinners' frame again.
    pub(crate) taken_at: Option<u64>,
    /// Where each part was last drawn, for clicks and the mouse.
    pub hits: Vec<HitBox>,
    /// The meters, sparklines and avatars it last drew, placed as images over its text (`images`),
    /// where they sit on the whole screen.
    pub meters: Vec<render::Image>,
    /// The diagrams it last laid out as pictures beside a board, placed the
    /// same way.
    pub pictures: Vec<render::Picture>,
    /// The description whose diagrams were last asked for, by its hash and
    /// theme, so a draw asks only once the chosen item's changes.
    pub(crate) diagrams_asked: Option<u64>,
    /// The screen it was last drawn on: the area right of
    /// the sidebar.
    pub size: (u16, u16),
    /// The sidebar's columns, which it leaves showing on its
    /// left; 0 to cover the whole screen.
    pub left: u16,
    /// Whether its groups and views are listed in a column of
    /// its own at its left (Settings' `mission_keep_tabs_sidebar`, or the
    /// sidebar hidden) rather than in the sidebar's place (`nav`).
    pub own_column: bool,
    /// The filter typed into the list of groups and views.
    pub nav_filter: Option<crate::ui::menu::Filter>,
    /// Where each part of that list was last drawn, on the whole screen.
    pub nav_hits: Vec<HitBox>,
    /// What of that list the mouse is over, lit while a click would press it.
    pub nav_hover: Option<Spot>,
    /// The first of that list's groups' lines drawn, when they run past its
    /// room.
    pub nav_top: usize,
    /// Whether the wheel put `nav_top` where it is, so the list stays there
    /// rather than following its chosen row, until a key or a view moves it.
    pub nav_scrolled: bool,
    /// The columns that list was last drawn in, on the whole screen.
    pub nav_area: Option<ratatui::layout::Rect>,
    /// The view last brought to the front, by its title ("Tabs" for the
    /// cards), for what going to one does.
    pub(crate) came: Option<String>,
    /// When the cards' spinners last turned (ms), which a box over mission
    /// control holds them to for `BOXED_SPIN_MS`.
    pub(crate) spun_at: i64,
    /// The views kept while this client has them in front, or opens on
    /// them, with nothing to show (`MissionView::stays_while_shown`): the
    /// Landing view with nothing landing, Autopilot's with the mode off.
    pub kept: Vec<ViewId>,
    /// Which rows the Reopen view shows (its menu's "Show only tabs" and
    /// "Show only sessions").
    pub reopen_kind: crate::usage::reopen::Kind,
    /// The views whose pane beside the list shows in the list's place, on a
    /// screen too narrow for both: `i` shows it and `i` or Esc goes back
    /// (the Landing view's output, the Inbox's ticket, the Slack thread, the Reminders' lists, the
    /// chosen routine, what reopening a row brings back).
    pub alone: std::collections::HashSet<ViewId>,
    /// How far the pane beside a board is scrolled (`J`, `K`, the wheel
    /// over it): the view and the item it was scrolled on, and its first
    /// line shown. Another view or item shows its pane from the top.
    pub side: Option<(usize, String, usize)>,
    /// How a native client laid that pane out itself.
    pub fits: Option<page::Fits>,
    /// The pane's scroll bar is being dragged (`Spot::PaneBar`), from where
    /// (`kit::scroll_grab`).
    pub pane_bar_drag: Option<crate::ui::kit::Grab>,
    /// The columns the pane beside each board was resized to, by its
    /// view's key (`View::key`), read from `SIDE_FILE` as mission control
    /// opens; a board missing takes its share of the screen
    /// (`render::side_width`).
    pub side_widths: HashMap<String, usize>,
    /// The pane's edge is being dragged (`Spot::SideEdge`): the column
    /// just past the pane's right end, which the mouse's column is taken
    /// from for its width.
    pub side_drag: Option<u16>,
    /// The view whose pane was resized since its width was last saved in
    /// `SIDE_FILE`, which the server does once a drag is let go.
    pub side_unsaved: Option<String>,
    /// The CI view's chosen failed check: the PR's item id and the check's
    /// key (`views::ci_check_key`, its name and page), so a look that changes which checks fail keeps the same one
    /// chosen; none, another item's, or a check no longer failing is the
    /// PR's own row, whose pane shows its first.
    pub ci_check: Option<(String, String)>,
    /// The view in front was just brought there, its cursor not moved
    /// since: the Notifications view by source then puts it on its newest
    /// notification, under the first heading, as its rows come.
    pub at_top: bool,
    /// What the Resources view sorts its tabs by (its `m` menu).
    pub resources_sort: crate::usage::resources_view::Sort,
    /// The day the Calendar view shows (YYYY-MM-DD), `h` and `l` moving
    /// it; `None` is today.
    pub calendar_day: Option<String>,
    /// The picture a click chose in what the view in front shows (a Slack
    /// thread's), which the view shows (`MissionView::picture_clicked`).
    pub picture_clicked: Option<usize>,
    /// The Slack file `p` last showed, by the message's item ID and the
    /// file's ID, for the next `p` to step past.
    pub slack_shown: Option<(String, String)>,
    /// The launch of the Slack file shown last, counted across the server
    /// (`MissionState::slack_launches`), so a failure says itself on the footer only for
    /// the attempt in front, never over a newer one's.
    pub slack_launch: u64,
    /// The Reminders view's chosen day, the keys moving it and the month
    /// following; `None` is today.
    pub reminders_day: Option<jiff::civil::Date>,
    /// The tab whose card shows its screen (`s`), and the
    /// cursor it was asked at: moving the cursor puts the card back.
    pub card_screen: Option<(TabId, isize)>,
    /// On a screen with room for one column of cards, whether
    /// the shelf's groups show their tabs or only their labels.
    pub shelf_open: bool,
    /// Whether the Tabs view's Other repos shows its tabs, opened by Enter
    /// or a click on its label while the sidebar's repository filter is on.
    pub other_repos_open: bool,
    /// Several views at once (from a view's `m` menu), the one with the focus being `view`.
    pub grid: Option<grid::Grid>,
    /// Each shown view's cell as last drawn, by its place in the grid: its
    /// columns and rows, which the keys lay out by.
    pub cells: Vec<(usize, (u16, u16))>,
    /// Among several views at once, where the one with the focus was last
    /// drawn in the view's area: its x, y, columns and rows, which its
    /// panes without the keys are greyed within (`without_keys`).
    pub cell_front: Option<(u16, u16, u16, u16)>,
    /// Whether Slack was shown as the view was last put together, alone or
    /// among several, so that it is seen once it no longer shows.
    pub slack_was_shown: bool,
    /// The view just brought to the front, or opened by name while in
    /// front, until the view is put together again: the Slack board then
    /// opens its section at the newest row.
    pub fresh: Option<ViewId>,
    /// The Slack board's messages shown since it came to the front, by
    /// item ID: its sections show one at a time, so leaving marks only
    /// these seen while others were never shown; `None` while the board
    /// hasn't been shown (the plain list shows the whole look).
    pub slack_viewed: Option<HashMap<String, Item>>,
    /// Every message of the Slack view's look, by item ID, whatever the
    /// filter leaves.
    pub slack_all: std::collections::HashSet<String>,
    /// Which of a view's panes has the focus, `C-w` and a direction moving
    /// it, and the view it was given in: another view has its list's.
    pub pane: Option<(usize, Pane)>,
    /// When `C-w` was pressed (ms), its second key awaited until
    /// `WINDOW_WAIT_MS` after it.
    pub window_key: Option<i64>,
    /// While the cursor walks the list of views, the place back and forward knew before
    /// the walk and when the cursor last moved (ms): the view it rests on
    /// joins the trail only `NAV_SETTLE_MS` after that, or on Enter, so a
    /// walk past several views is one step.
    pub nav_held: Option<(Option<String>, i64)>,
    /// M-j's picker's search of what the panes show (`tab_search_panes`):
    /// the text last searched for and what it found, the text a search is
    /// running for, and each pane's copied text with its `version` and
    /// the lines read, kept while the pane's output stands.
    pub panes_found: Option<(String, HashMap<TabId, pane_search::Found>)>,
    pub panes_searching: Option<String>,
    pub(crate) pane_copies: HashMap<PaneId, (u64, usize, Arc<Vec<String>>)>,
}

/// A view's panes from left to right, as Vim's windows: a side panel (the
/// Settings board's categories, the Slack board's sections), the list or board, and a pane beside it
/// (a ticket's, a PR's, a Slack thread). `C-w h` and `C-w l` move the focus
/// between them, and the focused one takes `j` and `k`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pane {
    Panel,
    #[default]
    List,
    Beside,
}

/// The columns before a pane beside a list where its rule may stand
/// (`render::light_divider`).
pub const RULE_ROOM: u16 = 3;

/// How long `C-w` waits for its second key.
pub const WINDOW_WAIT_MS: i64 = 1000;

/// How long the list of views' cursor rests on a view before back and
/// forward count it as visited (`Mission::nav_held`).
pub const NAV_SETTLE_MS: i64 = 1000;

impl Mission {
    pub fn new() -> Mission {
        Mission {
            view: 0,
            cursor: 0,
            filter: None,
            jump: None,
            focus: None,
            hover: None,
            scope: None,
            picker: false,
            folds: views::Folds::default(),
            usage_week: false,
            note: None,
            snap: Snapshot::default(),
            taken_at: None,
            hits: Vec::new(),
            meters: Vec::new(),
            pictures: Vec::new(),
            diagrams_asked: None,
            size: (0, 0),
            left: 0,
            own_column: false,
            nav_filter: None,
            nav_hits: Vec::new(),
            nav_hover: None,
            nav_top: 0,
            nav_scrolled: false,
            nav_area: None,
            came: None,
            spun_at: 0,
            kept: Vec::new(),
            reopen_kind: Default::default(),
            alone: Default::default(),
            side: None,
            fits: None,
            pane_bar_drag: None,
            side_widths: HashMap::new(),
            side_drag: None,
            side_unsaved: None,
            ci_check: None,
            at_top: false,
            resources_sort: crate::usage::resources_view::Sort::default(),
            calendar_day: None,
            picture_clicked: None,
            slack_shown: None,
            slack_launch: 0,
            reminders_day: None,
            card_screen: None,
            shelf_open: false,
            other_repos_open: false,
            grid: None,
            cells: Vec::new(),
            cell_front: None,
            slack_was_shown: false,
            fresh: None,
            slack_viewed: Default::default(),
            slack_all: Default::default(),
            pane: None,
            window_key: None,
            nav_held: None,
            panes_found: None,
            panes_searching: None,
            pane_copies: HashMap::new(),
        }
    }

    /// The columns of its own list of groups and views, its line beside
    /// it included: none unless it draws that list as a column of its own.
    pub fn nav_cols(&self) -> u16 {
        if self.own_column { nav::COLUMN + 1 } else { 0 }
    }

    /// Where the views are drawn from: right of the sidebar and of its own
    /// list of groups and views.
    pub fn view_left(&self) -> u16 {
        self.left + self.nav_cols()
    }

    /// Whether its list of groups and views is drawn in the sidebar's
    /// place.
    pub fn nav_in_sidebar(&self) -> bool {
        !self.own_column && self.left > 1
    }

    /// A column of the screen in the view's own columns; none left of it
    /// (the sidebar's).
    pub fn col_in(&self, col: u16) -> Option<u16> {
        col.checked_sub(self.view_left())
    }

    /// The columns and rows the view in front is laid out in: the screen,
    /// or with several views at once the focused one's cell.
    pub fn laid(&self) -> (u16, u16) {
        self.grid
            .as_ref()
            .and_then(|g| self.cells.iter().find(|(cell, _)| *cell == g.focus))
            .map_or(self.size, |(_, size)| *size)
    }

    /// The rows a view shown at once has for its items, as `grid::drawn`
    /// lays it out: its cell under the label, less the lines of its error.
    fn cell_body(&self, view: &View) -> usize {
        let (cols, rows) = self.laid();
        let error = view.data.error.as_deref().map_or(0, |e| {
            crate::sidebar::text::wrap(e, (cols as usize).saturating_sub(4)).len()
        });
        (rows as usize).saturating_sub(1 + error)
    }

    /// Whether the focused view's cell leaves an item out (`grid::hidden`).
    fn cell_hides(&self, view: &View, item: &Item) -> bool {
        grid::hidden(
            view,
            item,
            self.cell_body(view),
            self.calendar_day.is_none(),
        )
    }

    /// Whether the cursor passes over an item of the view in front: in a
    /// grouped view a heading or a row `views::passed_over` names, and with
    /// several views at once a row its cell doesn't show (`grid::hidden`).
    /// The Work map's headings, which Enter folds, are rows to rest on.
    pub fn passes_over(&self, item: &crate::items::Item) -> bool {
        let Some(view) = self.current() else {
            return false;
        };
        (views::grouped(&view.id) && views::passed_over(item, self.week_only_hidden()))
            || (self.grid.is_some() && self.cell_hides(view, item))
    }

    /// A view's slug, by its place (0 the tabs).
    pub fn slug_at(&self, at: usize) -> Option<String> {
        match at.checked_sub(1) {
            None => Some(grid::TABS.to_string()),
            Some(i) => self.snap.views.get(i).map(View::key),
        }
    }

    /// A view's place by its slug.
    pub fn place_of(&self, slug: &str) -> Option<usize> {
        if slug == grid::TABS {
            return Some(0);
        }
        self.snap
            .views
            .iter()
            .position(|v| v.key() == slug)
            .map(|i| i + 1)
    }

    /// The views shown at once that are there now: each one's place in
    /// the grid and in mission control.
    pub fn grid_shown(&self) -> Vec<(usize, usize)> {
        let Some(g) = &self.grid else {
            return Vec::new();
        };
        g.choice
            .views
            .iter()
            .enumerate()
            .filter_map(|(cell, slug)| self.place_of(slug).map(|at| (cell, at)))
            .collect()
    }

    /// Whether several views show at once with the view keyed `key` among
    /// them.
    pub fn grid_has(&self, key: &str) -> bool {
        self.grid
            .as_ref()
            .is_some_and(|g| g.choice.views.iter().any(|v| v == key))
    }

    /// The row a grid's cell for view `at` starts on before it was ever
    /// left on one: the Slack board's first section at its newest row, as
    /// it opens alone, else `kept`.
    pub fn first_row(&self, at: usize, kept: isize) -> isize {
        match at.checked_sub(1).and_then(|i| self.snap.views.get(i)) {
            Some(v) if v.id == crate::day::slack_view::ID => {
                slack_board::section_step(&v.data.items, kept, 0)
            }
            _ => kept,
        }
    }

    /// Gives the view in the grid's place `cell` the focus: the cursor of
    /// the one that had it kept for it, and its own taken up.
    pub fn focus_cell(&mut self, cell: usize) {
        // The view given the focus starts on its list, as Tab hands the
        // keys back to it within one view.
        self.pane = None;
        let cursor = self.cursor;
        let chosen = self.chosen_id();
        let Some(g) = self.grid.as_mut() else {
            return;
        };
        if cell >= g.choice.views.len() || cell == g.focus {
            return;
        }
        g.cursors[g.focus] = cursor;
        g.chosen[g.focus] = chosen;
        g.focus = cell;
        let slug = g.focused().to_string();
        let (kept, id) = (g.cursors[cell], g.chosen[cell].clone());
        if let Some(at) = self.place_of(&slug) {
            self.view = at;
            // The item or tab it was left on, where it is now, else the
            // same row.
            self.cursor = match id {
                Some(id) => self.place_of_id(&id).unwrap_or(kept),
                None => self.first_row(at, kept),
            };
            self.scope = None;
            self.filter = None;
            self.focus = None;
        }
    }

    /// What the cursor is on, kept by its id: the chosen item, or on the
    /// cards the chosen tab (`tab:<id>`).
    fn chosen_id(&self) -> Option<String> {
        if self.view == 0 {
            let at = usize::try_from(self.cursor).ok()?;
            return self.order().get(at).map(|t| format!("tab:{}", t.0));
        }
        self.chosen_item().map(|i| i.id.clone())
    }

    /// Where an id `chosen_id` gave is in the view in front now.
    fn place_of_id(&self, id: &str) -> Option<isize> {
        let at = match self.current() {
            None => self
                .order()
                .iter()
                .position(|t| format!("tab:{}", t.0) == id),
            Some(view) => view.data.items.iter().position(|i| i.id == id),
        };
        at.map(|i| i as isize)
    }

    /// Tab and Shift-Tab in a grid: the next or last view shown, round.
    pub fn next_cell(&mut self, by: isize) {
        let shown = self.grid_shown();
        let Some(focus) = self.grid.as_ref().map(|g| g.focus) else {
            return;
        };
        let Some(at) = shown.iter().position(|(cell, _)| *cell == focus) else {
            return;
        };
        let to = shown[(at as isize + by).rem_euclid(shown.len() as isize) as usize].0;
        self.focus_cell(to);
    }

    /// Keeps the view in front the one with the grid's focus once the
    /// views are put together again: a view gone gives the focus to the
    /// first still there, and the grid goes with fewer than two.
    pub fn settle_grid(&mut self) {
        let shown = self.grid_shown();
        let Some(g) = self.grid.as_mut() else {
            return;
        };
        if shown.len() < 2 {
            self.grid = None;
            return;
        }
        match shown.iter().find(|(cell, _)| *cell == g.focus) {
            Some(&(_, at)) => self.view = at,
            None => {
                let (cell, at) = shown[0];
                g.focus = cell;
                let (kept, left_on) = (g.cursors[cell], g.chosen[cell].is_some());
                self.view = at;
                self.cursor = if left_on {
                    kept
                } else {
                    self.first_row(at, kept)
                };
            }
        }
    }

    /// The first line the pane beside a board shows: where it was scrolled
    /// while the view and what it shows are the ones it was scrolled on,
    /// else the top.
    pub fn side_top(&self) -> usize {
        match (&self.side, self.side_key()) {
            (Some((view, id, top)), Some(key)) if *view == self.view && *id == key => *top,
            _ => self.side_start(),
        }
    }

    /// What the pane beside shows, which its scroll is kept for: the chosen
    /// item, or none (the Calendar's next day on an empty one); in the
    /// Reminders view with the chosen day too, which it may not be on.
    pub(super) fn side_key(&self) -> Option<String> {
        if let Some(v) = self.current().filter(|v| v.id == reminders::ID) {
            return Some(reminders::scroll_key(self, v));
        }
        Some(self.chosen_item().map_or("", |i| i.id.as_str()).to_string())
    }

    /// Where the pane beside a list starts before it is scrolled: the top,
    /// but in the CI view a few lines above the chosen check's line that
    /// says why, so it shows without scrolling.
    fn side_start(&self) -> usize {
        match (self.current(), self.chosen_item()) {
            (Some(view), Some(item)) if view.id == crate::mission::ci_view::ID => {
                ci_view::ci_why_row(item, self.chosen_check().unwrap_or(0))
                    .map_or(0, |row| row.saturating_sub(ci_view::CI_ABOVE_WHY))
            }
            _ => 0,
        }
    }

    /// The CI view's chosen failed check, by its place among the chosen
    /// PR's now; `None` on the PR's own row, and once a look finds the
    /// chosen check no longer failing.
    pub fn chosen_check(&self) -> Option<usize> {
        let (id, key) = self.ci_check.as_ref()?;
        let view = self.current()?;
        let item = self.chosen_item()?;
        if view.id != crate::mission::ci_view::ID || item.id != *id {
            return None;
        }
        views::ci_checks(item)
            .iter()
            .position(|c| views::ci_check_key(c) == *key)
    }

    /// Scrolls the pane beside a board by `lines` (up when negative),
    /// kept between its top and `last`, the most its first line shown can
    /// be; false when it didn't move.
    /// The thumb's row a press on the pane's scroll bar's `row` takes it by.
    pub fn side_bar_grab(&self, (row, body, total): (usize, usize, usize)) -> crate::ui::kit::Grab {
        let top = self.side_top().min(total.saturating_sub(body));
        crate::ui::kit::scroll_grab(total, top, body, body, row)
    }

    /// The pane beside a board scrolled by a press on its scroll bar's
    /// `row` (a page toward it) or a drag to it (`drag`, the thumb's row
    /// it was taken by).
    pub fn side_bar_to(
        &mut self,
        (row, body, total): (usize, usize, usize),
        drag: Option<crate::ui::kit::Grab>,
    ) -> bool {
        let last = total.saturating_sub(body);
        let was = self.side_top().min(last);
        let to = if let Some(grab) = drag {
            crate::ui::kit::scroll_drag(total, body, body, row, grab)
        } else {
            crate::ui::kit::scroll_press(total, was, body, body, row).unwrap_or(was)
        };
        self.scroll_side(to as isize - was as isize, last)
    }

    pub fn scroll_side(&mut self, lines: isize, last: usize) -> bool {
        let Some(id) = self.side_key() else {
            return false;
        };
        let was = self.side_top().min(last);
        let to = was.saturating_add_signed(lines).min(last);
        let stale =
            matches!(&self.side, Some((v, i, top)) if *v == self.view && *i == id && *top != to);
        if to == was && !stale {
            return false;
        }
        self.side = Some((self.view, id, to));
        true
    }

    /// The view in front's key and the columns its board's pane takes now,
    /// while it shows one beside the board; `None` with no pane there.
    fn side_shown(&self) -> Option<(String, usize)> {
        let view = self.current()?;
        let key = view.key();
        let width = render::side_width(self, &key, self.laid().0 as usize);
        let shown = width > 0 && render::item_beside(self).is_some();
        shown.then_some((key, width))
    }

    /// Moves the left edge of the pane beside the board in front by
    /// `cells` columns, left (widening it) when negative, kept as
    /// `render::side_width` keeps it, for the server to save
    /// (`side_unsaved`); false with no pane shown, or when it didn't move.
    pub fn resize_side(&mut self, cells: isize) -> bool {
        let Some((_, width)) = self.side_shown() else {
            return false;
        };
        self.set_side_width(width.saturating_add_signed(-cells))
    }

    /// The pane beside the board in front made `width` columns wide, as
    /// `resize_side` makes it; false when it didn't change.
    pub fn set_side_width(&mut self, width: usize) -> bool {
        let Some((key, was)) = self.side_shown() else {
            return false;
        };
        self.side_widths.insert(key.clone(), width);
        let now = render::side_width(self, &key, self.laid().0 as usize);
        self.side_widths.insert(key.clone(), now);
        if now == was {
            return false;
        }
        self.side_unsaved = Some(key);
        true
    }

    /// Lets the pane's scroll go once another view or item is chosen, so
    /// coming back to the one it was made on shows that pane from the top.
    pub fn forget_side_elsewhere(&mut self) {
        // A chosen CI check no longer failing lets go, with its scroll.
        if self.ci_check.is_some() && self.chosen_check().is_none() {
            self.ci_check = None;
            self.side = None;
        }
        let chosen = self.side_key();
        if self
            .side
            .as_ref()
            .is_some_and(|(view, id, _)| *view != self.view || chosen.as_ref() != Some(id))
        {
            self.side = None;
        }
    }

    /// The Slack messages leaving the view marks seen: `None` for all of
    /// them, as when every one was shown, else those the board's sections
    /// showed.
    pub fn slack_seen(&self) -> Option<Vec<Item>> {
        let viewed = self.slack_viewed.as_ref()?;
        if self.slack_all.iter().all(|id| viewed.contains_key(id)) {
            return None;
        }
        Some(viewed.values().cloned().collect())
    }

    /// The most the first line of the pane beside a board can be, as it
    /// was last drawn; `None` with no pane shown.
    /// The view in front's panes from left to right, as last drawn.
    pub fn panes(&self) -> Vec<Pane> {
        let panel = self
            .current()
            .is_some_and(|v| mission_view::of(v.id).is_some_and(|own| own.has_panel(v, self)));
        let beside = self.side_last().is_some();
        [
            (panel, Pane::Panel),
            (true, Pane::List),
            (beside, Pane::Beside),
        ]
        .into_iter()
        .filter_map(|(shown, pane)| shown.then_some(pane))
        .collect()
    }

    /// The pane with the focus: the list, unless one of the view in front's
    /// other panes was given it and still shows.
    pub fn pane_now(&self) -> Pane {
        match self.pane {
            Some((view, pane)) if view == self.view && self.panes().contains(&pane) => pane,
            _ => Pane::List,
        }
    }

    /// The first item of each section the view in front stacks in its list,
    /// where `C-w j` and `C-w k` go: the items between headings, or with
    /// none of the same group (Usage's by kind: its tabs, services and
    /// sessions), each section's first the cursor can rest on. Empty for
    /// the tabs, a view of one section, and a board whose sections stand
    /// side by side or in a panel of their own, where `h` and `l` or the
    /// panel reach them.
    /// Whether the view in front is a board whose sections stand side by
    /// side or in a panel of their own.
    fn side_by_side(&self, view: &View) -> bool {
        view.columns().is_some()
            || crate::day::slack_view::board_shown(view)
            || mission_view::of(view.id).is_some_and(|own| own.side_by_side(view, self))
    }

    /// The first item of each group a board stands side by side (the Keys
    /// board's groups, a board's columns; each of the month's reminders),
    /// where Tab goes on such a board;
    /// empty for a view that isn't one, or has a single group.
    pub fn board_groups(&self) -> Vec<usize> {
        let Some(view) = self.current() else {
            return Vec::new();
        };
        if !self.side_by_side(view) {
            return Vec::new();
        }
        let items = &view.data.items;
        let mut starts: Vec<usize> = if keys_view::board_shown(self, view, self.laid().0 as usize) {
            keys_view::groups(items).iter().map(|g| g.rows[0]).collect()
        } else if view.id == reminders::ID {
            // The month's reminders: `j` and `k` move a week there, never
            // between a day's reminders, so each is a stop.
            (0..items.len())
                .filter(|&i| !self.passes_over(&items[i]))
                .collect()
        } else if let Some(columns) = view.columns() {
            columns
                .iter()
                .filter_map(|c| items.iter().position(|i| i.group.as_deref() == Some(*c)))
                .collect()
        } else {
            // Its group, or the section a board keeps in its data (the
            // Routines board's Recurring, Once and Ran once).
            let kind = |item: &Item| {
                item.group
                    .clone()
                    .or_else(|| item.data.get("section").map(ToString::to_string))
            };
            let mut last: Option<Option<String>> = None;
            let mut out = Vec::new();
            for (i, item) in items.iter().enumerate() {
                // A heading starts a section of its own rows.
                if views::is_header(item) {
                    last = None;
                    continue;
                }
                if self.passes_over(item) {
                    continue;
                }
                let this = kind(item);
                if last.as_ref() != Some(&this) {
                    out.push(i);
                    last = Some(this);
                }
            }
            out
        };
        starts.sort_unstable();
        starts.dedup();
        if starts.len() < 2 {
            starts.clear();
        }
        starts
    }

    pub fn sections(&self) -> Vec<usize> {
        let Some(view) = self.current() else {
            return Vec::new();
        };
        if self.side_by_side(view) {
            return Vec::new();
        }
        let kind = |item: &crate::items::Item| -> Option<String> {
            if view.id == crate::usage::usage_view::ID {
                return item.id.split_once(':').map(|(kind, _)| kind.to_string());
            }
            if inbox_view::shown(view) {
                return inbox_view::day_of(item, &self.snap.tz).map(|d| d.to_string());
            }
            item.group.clone()
        };
        let mut starts = Vec::new();
        // The kind of the row before, none at the top or after a heading
        // the cursor passes over (a new section); a heading it rests on
        // (the Work map's repositories, a folded one with nothing under it)
        // starts its section itself, its rows going on with it.
        let mut last: Option<Option<String>> = None;
        let mut under_heading = false;
        for (i, item) in view.data.items.iter().enumerate() {
            // The line a repository's merged work folds under is one of
            // its rows.
            let heading = views::is_header(item) && !views::is_fold_line(item);
            if self.passes_over(item) {
                if heading {
                    last = None;
                    under_heading = false;
                }
                continue;
            }
            if heading {
                starts.push(i);
                last = None;
                under_heading = true;
                continue;
            }
            let this = kind(item);
            let new_section = match &last {
                None => !under_heading,
                Some(kind) => *kind != this,
            };
            if new_section {
                starts.push(i);
            }
            under_heading = false;
            last = Some(this);
        }
        if starts.len() < 2 {
            starts.clear();
        }
        starts
    }

    /// Whether `C-w` waits for its second key, at `now` (ms).
    pub fn window_waits(&self, now: i64) -> bool {
        self.window_key
            .is_some_and(|at| now.saturating_sub(at) <= WINDOW_WAIT_MS)
    }

    /// Whether `pane` shows what `now`, the pane with the keys, has chosen,
    /// and so stays lit beside it: the pane beside shows the list's chosen
    /// row, and the list the panel's chosen category or section.
    fn previews(now: Pane, pane: Pane) -> bool {
        matches!(
            (now, pane),
            (Pane::List, Pane::Beside) | (Pane::Panel, Pane::List)
        )
    }

    /// What of the screen doesn't have the keys, to grey (`kit::unfocused`)
    /// once it is drawn, with the view in `area`: the whole view while the
    /// focus is in the list of groups and views, else that list and every
    /// pane of the view but `pane_now` and what it `previews`; among several views at once, every
    /// view but the one with the focus too. Where the panes are comes from the
    /// hit boxes the view was just drawn with, so no board says it twice:
    /// the pane beside is its `Spot::Side` rows, the panel its categories'
    /// or sections' columns, and the list what is left of each row.
    fn without_keys(&self, area: ratatui::layout::Rect) -> Vec<ratatui::layout::Rect> {
        use ratatui::layout::Rect;
        let mut out = Vec::new();
        if let Some(nav) = self.nav_area {
            if matches!(self.focus, Some(Focus::View(_) | Focus::Group(_))) {
                return vec![area];
            }
            out.push(nav);
        }
        // Among several views at once, every view but the one with the
        // focus, whose panes are greyed within its own cell.
        out.extend(
            self.hits
                .iter()
                .filter(|h| matches!(h.spot, Spot::Cell(_)))
                .map(|h| Rect::new(area.x + h.x0, area.y + h.y, h.x1 + 1 - h.x0, 1)),
        );
        // The last row is the footer's keys.
        let whole = (0, 0, area.width, area.height.saturating_sub(1));
        let (left, first, cols, rows) = match (&self.grid, self.cell_front) {
            (Some(_), Some(cell)) => cell,
            (Some(_), None) => return out,
            (None, _) => whole,
        };
        let (right, end) = ((left + cols).min(whole.2), (first + rows).min(whole.3));
        let panes = self.panes();
        if panes.len() < 2 {
            return out;
        }
        let now = self.pane_now();
        let lit = |pane: Pane| pane == now || Self::previews(now, pane);
        let sections = self
            .current()
            .is_some_and(crate::day::slack_view::board_shown);
        // A pane drawn in the list's place previews nothing shown, so it
        // is greyed while the list has the keys; its board marks it so.
        let list_drawn = !self.hits.iter().any(|h| {
            h.spot == Spot::InPlace && (first..end).contains(&h.y) && (left..=right).contains(&h.x1)
        });
        let in_panel = |h: &HitBox| match h.spot {
            Spot::Category(_) => true,
            Spot::Choose(_) => sections && usize::from(h.x1 - h.x0) + 1 == slack_board::SECTIONS_W,
            _ => false,
        };
        let in_pane = |h: &HitBox| {
            in_panel(h)
                || matches!(
                    h.spot,
                    Spot::Side(_)
                        | Spot::Index(_)
                        | Spot::Day(_)
                        | Spot::Menu(_)
                        | Spot::Part(..)
                        | Spot::Check(..)
                        | Spot::Choose(_)
                )
        };
        let Some(top) = self.hits.iter().filter(|h| in_pane(h)).map(|h| h.y).min() else {
            return out;
        };
        // The panel's columns, down every row of the view's body.
        let panel = panes.contains(&Pane::Panel).then(|| {
            let of = self.hits.iter().filter(|h| in_panel(h));
            (
                of.clone().map(|h| h.x0).min().unwrap_or(0),
                of.map(|h| h.x1 + 1).max().unwrap_or(0),
            )
        });
        let mut put = |x0: u16, x1: u16, y: u16| {
            if x1 > x0 {
                out.push(Rect::new(area.x + x0, area.y + y, x1 - x0, 1));
            }
        };
        for y in top.max(first)..end {
            let beside = self
                .hits
                .iter()
                .find(|h| h.y == y && matches!(h.spot, Spot::Side(_)))
                .map(|h| (h.x0, (h.x1 + 1).min(right)));
            let from = panel.map_or(left, |(_, x1)| x1);
            // The rule before the pane beside is left, which the pane with
            // the keys lights (`render::light_divider`).
            let to = beside.map_or(right, |(x0, _)| x0.saturating_sub(RULE_ROOM));
            let beside_lit = now == Pane::Beside || (list_drawn && lit(Pane::Beside));
            if let (Some((x0, x1)), false) = (beside, beside_lit) {
                put(x0, x1, y);
            }
            if let (Some((x0, x1)), true) = (panel, !lit(Pane::Panel)) {
                put(x0, x1, y);
            }
            if !lit(Pane::List) {
                put(from, to, y);
            }
        }
        out
    }

    /// The view in front, after the tabs; `None` on the tabs.
    /// Whether the Usage view's services with no requests today are left
    /// out, as today's board leaves them (the week's board and the plain
    /// list show them).
    pub fn week_only_hidden(&self) -> bool {
        !self.usage_week && self.laid().0 as usize >= crate::usage::usage_view::BOARD_AT
    }

    /// The view in front as back and forward know it (`View::slug`, the
    /// Tabs view's `grid::TABS`); none for M-j's and M-o's pickers, which
    /// are a way to a tab rather than a place.
    pub fn trail_view(&self) -> Option<String> {
        if self.picker {
            return None;
        }
        if let Some((held, at)) = &self.nav_held
            && crate::util::now_ms().saturating_sub(*at) < NAV_SETTLE_MS
        {
            return held.clone();
        }
        Some(self.view_shown())
    }

    /// The view on the screen (`View::slug`, the Tabs view's `grid::TABS`),
    /// rested on or not.
    pub fn view_shown(&self) -> String {
        self.current()
            .map_or_else(|| grid::TABS.to_string(), View::slug)
    }

    /// Ends a walk of the list of views that has rested `NAV_SETTLE_MS`
    /// (or Enter ended), whether there was one: the view on the screen is
    /// then the place, and a later change of view is no walk.
    pub fn take_settled_walk(&mut self) -> bool {
        let rested = self
            .nav_held
            .as_ref()
            .is_some_and(|(_, at)| crate::util::now_ms().saturating_sub(*at) >= NAV_SETTLE_MS);
        if rested {
            self.nav_held = None;
        }
        rested
    }

    /// Whether the list of views' cursor was walked and hasn't rested
    /// (`nav_held`), the view on the screen not yet on the trail.
    pub fn walk_unsettled(&self) -> bool {
        !self.picker && self.nav_held.is_some()
    }

    pub fn current(&self) -> Option<&View> {
        self.view
            .checked_sub(1)
            .and_then(|i| self.snap.views.get(i))
    }

    /// The bar's groups and the views in each (`views::groups`).
    pub fn groups(&self) -> Vec<(Group, Vec<usize>)> {
        views::groups(&self.snap.views)
    }

    /// The tabs in the order the cards show them.
    pub fn order(&self) -> Vec<TabId> {
        let g = tabs_view::tabs_grid(self, self.laid().0 as usize);
        g.order.iter().map(|&i| self.snap.tabs[i].id).collect()
    }

    /// The tab PR `number` of `repo` is open in, among every tab, a filter
    /// or not (the shown tabs when the snapshot holds no others).
    pub fn pr_tab(&self, number: u64, repo: &str) -> Option<&TabModel> {
        let tabs = if self.snap.all_tabs.is_empty() {
            &self.snap.tabs
        } else {
            &self.snap.all_tabs
        };
        ci_view::tab_of_pr(tabs, number, repo)
    }

    /// The chosen item of a view after the tabs.
    pub fn chosen_item(&self) -> Option<&Item> {
        let at = usize::try_from(self.cursor).ok()?;
        let view = self.current()?;
        // A row its cell leaves out (the Calendar's day all over) is
        // none to act on.
        view.data
            .items
            .get(at)
            .filter(|i| self.grid.is_none() || !self.cell_hides(view, i))
    }
}

impl Default for Mission {
    fn default() -> Mission {
        Mission::new()
    }
}

/// The keys `bindings` gives the pane resize actions left and right, as
/// the footer names them, each whole so a click on it presses it: both a
/// space apart, or the one bound; each the shortest bound to it.
pub fn side_keys(bindings: &crate::mux::keys::Bindings) -> String {
    use crate::mux::Direction;
    use crate::mux::keys::Action;
    let key_for = |toward: Direction| {
        bindings
            .root
            .iter()
            .filter(|(_, a)| matches!(a, Action::Resize(d, _) if *d == toward))
            .map(|(k, _)| crate::ui::palette::shown_key(&k.notation()))
            .min_by(|a, b| (a.len(), a).cmp(&(b.len(), b)))
    };
    match (key_for(Direction::Left), key_for(Direction::Right)) {
        (Some(left), Some(right)) => format!("{left} {right}"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => String::new(),
    }
}

/// Where the widths the panes beside the boards were resized to are kept,
/// in the state directory: `{ "<view key>": <columns> }`.
const SIDE_FILE: &str = "mission-side.json";

/// The widths kept in `SIDE_FILE`, none when it can't be read.
pub fn side_widths() -> HashMap<String, usize> {
    std::fs::read_to_string(crate::paths::state_dir().join(SIDE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// `width` kept in `SIDE_FILE` for the view `key`, beside what another
/// client kept for the others.
pub fn save_side_width(key: &str, width: usize) {
    let mut widths = side_widths();
    widths.insert(key.to_string(), width);
    if let Ok(text) = serde_json::to_string_pretty(&widths) {
        let _ = crate::util::write_atomic(crate::paths::state_dir().join(SIDE_FILE), text);
    }
}

impl Overlay for Mission {
    fn kind(&self) -> &'static str {
        "mission"
    }

    fn covers_screen(&self) -> bool {
        true
    }

    /// A hand over anything a click presses (a view's name, a card, a row,
    /// a chip, a footer's key), the arrow elsewhere, among them the pane
    /// beside a board, which only the wheel scrolls, and the spare columns
    /// beside a capped view; left of its parts, the sidebar's.
    fn pointer(&self, col: u16, row: u16, _look: &Look) -> Option<crate::ui::pointer::Pointer> {
        use crate::ui::pointer::Pointer;
        // Over its list of groups and views, a hand on what a click presses.
        if self.nav_area.is_some_and(|a| {
            col >= a.x && col < a.x + a.width && row >= a.y && row < a.y + a.height
        }) {
            let on = self
                .nav_hits
                .iter()
                .any(|h| h.y == row && col >= h.x0 && col <= h.x1);
            return Some(if on { Pointer::Hand } else { Pointer::Arrow });
        }
        // The spare columns beside a capped view take no clicks, and cover
        // what is under them, a pane's own shape included.
        let Some(col) = self.col_in(col) else {
            return (col >= self.left).then_some(Pointer::Arrow);
        };
        let hit = self
            .hits
            .iter()
            .find(|h| h.y == row && col >= h.x0 && col <= h.x1)
            .map(|h| h.spot);
        Some(match hit {
            None | Some(Spot::Side(_)) => Pointer::Arrow,
            Some(_) => Pointer::Hand,
        })
    }

    fn draw(&mut self, buf: &mut Buffer, look: &Look) {
        // A card's screen (`s`) ends once the cursor has moved off it.
        if self.card_screen.is_some_and(|(_, at)| at != self.cursor) {
            self.card_screen = None;
        }
        let whole = buf.area;
        let left = self.left.min(whole.width.saturating_sub(1));
        // Its groups and views, in the sidebar's place or a column of its
        // own (src/mission/nav.rs).
        self.nav_hits.clear();
        self.nav_area = None;
        let nav = self.nav_cols().min(whole.width - left);
        let list = if self.nav_in_sidebar() {
            Some((
                ratatui::layout::Rect::new(whole.x, whole.y, left - 1, whole.height),
                false,
            ))
        } else {
            (nav > 1).then(|| {
                let at = ratatui::layout::Rect::new(whole.x + left, whole.y, nav - 1, whole.height);
                (at, true)
            })
        };
        if let Some((at, column)) = list {
            let (lines, hits, top) =
                nav::lines(self, at.width as usize, at.height as usize, column);
            self.nav_top = top;
            crate::sidebar::render::draw(buf, at, &lines);
            // Its line on the right, plain: in the sidebar's place, without
            // the tabs' scroll bar the sidebar drew there.
            let edge = at.x + at.width;
            if edge < whole.x + whole.width {
                let line = ratatui::style::Style::new().fg(crate::ui::kit::border(&look.theme));
                for y in at.y..at.y + at.height {
                    buf[(edge, y)].set_symbol("│").set_style(line);
                }
            }
            self.nav_hits = hits
                .into_iter()
                .map(|h| HitBox {
                    y: h.y + at.y,
                    x0: h.x0 + at.x,
                    x1: h.x1 + at.x,
                    spot: h.spot,
                })
                .collect();
            self.nav_area = Some(at);
        }
        let left = left + nav;
        let area =
            ratatui::layout::Rect::new(whole.x + left, whole.y, whole.width - left, whole.height);
        self.size = (area.width, area.height);
        self.forget_side_elsewhere();
        let (lines, hits, images, pictures) = if self.grid.is_some() {
            grid::drawn(self, area.width as usize, area.height as usize)
        } else {
            render::drawn(self, area.width as usize, area.height as usize)
        };
        self.hits = hits;
        self.pictures = pictures
            .into_iter()
            .map(|picture| render::Picture {
                x: picture.x + area.x,
                y: picture.y + area.y,
                ..picture
            })
            .collect();
        self.meters = images
            .into_iter()
            .map(|meter| render::Image {
                x: meter.x + area.x,
                y: meter.y + area.y,
                ..meter
            })
            .collect();
        crate::sidebar::render::draw(buf, area, &lines);
        for rect in self.without_keys(area) {
            crate::ui::kit::unfocused(buf, rect, &look.theme);
        }
    }

    fn draw_frame(&mut self, canvas: &mut dyn crate::ui::Canvas, look: &Look) {
        self.draw(canvas.cells(), look);
        let Some(frame) = crate::mux::compose::Frame::of(canvas) else {
            return;
        };
        for image in &self.meters {
            let area = ratatui::layout::Rect::new(image.x, image.y, image.width, image.height);
            match &image.shape {
                render::Shape::Meter { frac, color, tick } => {
                    crate::ui::images::meter(frame, &image.name, area, *frac, *color, *tick)
                }
                render::Shape::Series {
                    bars,
                    max,
                    over,
                    marks,
                } => crate::ui::images::series(frame, &image.name, area, bars, *max, *over, marks),
                render::Shape::Switch { on } => {
                    crate::ui::images::switch(frame, &image.name, area, *on)
                }
                render::Shape::Keyboard { heat, outlined } => crate::ui::images::keyboard(
                    frame,
                    &image.name,
                    area,
                    heat,
                    outlined,
                    crate::mux::compose::colors::ACCENT,
                ),
                render::Shape::Avatar { who, label, color } => {
                    let photo = who.as_ref().and_then(|w| self.snap.photos.get(w));
                    crate::ui::images::avatar(
                        frame,
                        &image.name,
                        area,
                        label,
                        *color,
                        photo.map(|p| p.as_ref()),
                    )
                }
                render::Shape::Screen { shot } => crate::ui::images::screen(frame, area, shot),
                render::Shape::Emoji { name } => {
                    if let Some(crate::day::slack_emoji::Custom::Picture(img)) =
                        self.snap.slack_emoji.get(name)
                    {
                        crate::ui::images::emoji(frame, &image.name, area, img)
                    }
                }
                render::Shape::Picture { key } => {
                    if let Some(p) = self.snap.slack_pictures.get(key) {
                        crate::ui::images::picture_shared(
                            frame,
                            &image.name,
                            area,
                            key,
                            &p.image,
                            p.content,
                        );
                    }
                }
            }
        }
        for picture in &self.pictures {
            if let Some(diagram) = self.snap.diagrams.get(&picture.key) {
                crate::ui::images::picture_cut(
                    frame,
                    picture.id,
                    ratatui::layout::Rect::new(picture.x, picture.y, picture.cols, picture.shown),
                    picture.from,
                    picture.rows,
                    &diagram.image,
                    diagram.content,
                );
            }
        }
    }

    // The server takes mission control's keys and mouse itself
    // (`Server::mission_input`), with the whole server at hand.
    fn key(&mut self, _key: Key, _look: &Look) -> Step {
        Step::Same
    }

    fn mouse(&mut self, _mouse: Mouse, _look: &Look) -> Step {
        Step::Same
    }
}

/// What an option that worked under the busy box leaves the server to do
/// once it has answered.
#[derive(Debug)]
pub enum After {
    /// An Inbox notification marked read: off the view at once.
    DropInbox(String),
    /// Worktrees removed: the Work map reads them again.
    Worktrees,
    /// A ticket closed: the ticket board and the Inbox ask again.
    Tickets,
    /// An invitation answered, or not (`None`): the feed is read again.
    Answered(Option<(Box<CalEvent>, Rsvp)>),
    /// One of your Slack reminders marked complete: off the view at once.
    SlackReminderDone(String),
    /// A Slack reply sent: what came before it in its conversation and
    /// thread read, and the look made again so the reply shows.
    SlackReplied {
        /// It as sent (`Reply::sent`), its ts empty when Slack didn't say.
        sent: Box<crate::day::slack::Message>,
        /// The thread the item was in, as `Reply::shown`.
        shown: Option<String>,
        /// Why your own token, stored, wasn't used, said in a box.
        token_refused: Option<String>,
    },
    /// A Slack reply that wasn't sent: its box again, the text kept, so
    /// it can be sent once the connector answers.
    SlackReplyAgain {
        reply: Box<crate::day::slack_reply::Reply>,
        text: String,
        /// The people the text mentions.
        mentions: Vec<crate::day::slack_reply::Mention>,
        why: String,
    },
    /// A Slack reply left as a draft in Slack: a box says where, and
    /// offers to go there (`link`, when Slack gave one). `opening` is what
    /// opening it said, when it didn't open.
    SlackDrafted {
        reply: Box<crate::day::slack_reply::Reply>,
        link: Option<String>,
        opening: Option<String>,
        /// Why your own token, stored, wasn't used.
        token_refused: Option<String>,
    },
    /// A draft Slack didn't make: a box says why, then the reply's box
    /// again with the text kept.
    SlackNoDraft {
        reply: Box<crate::day::slack_reply::Reply>,
        text: String,
        /// The people the text mentions.
        mentions: Vec<crate::day::slack_reply::Mention>,
        why: String,
        /// Slack already has an unsent draft there, which the box offers
        /// to go to.
        draft_there: bool,
    },
    /// Linear has said which state closing a ticket moves it to: asked
    /// about first, since it changes Linear for everyone.
    CloseTicket {
        ticket: String,
        title: String,
        issue: String,
        state: String,
        name: String,
    },
}

/// What the server is told for mission control.
#[derive(Debug)]
pub enum MissionEvent {
    /// Time for the spinners to turn.
    Spin,
    /// An option at work under the busy box has done: the box, and what to
    /// say of it.
    Done {
        client: ClientId,
        busy: Option<u64>,
        note: Option<String>,
        after: Option<After>,
    },
    /// What the busy box says, once the work knows more: where a link
    /// opens.
    Relabel { client: ClientId, text: String },
    /// A Slack file that couldn't be shown, after its choice said it was
    /// showing: `text` in a box, and on mission control's footer while it
    /// is open, `launch` is still the attempt shown last
    /// (`Mission::slack_launch`) and the footer is empty or still says
    /// `over`, what the choice said there.
    SlackUnshown {
        client: ClientId,
        launch: u64,
        over: String,
        text: String,
    },
    /// The rest of what an answer or a typed command presses in a pane,
    /// once what came before has landed.
    Press {
        pane: PaneId,
        presses: Vec<crate::agent::screen::Press>,
    },
    /// After an answer: the tab's prompt read again, the next question of
    /// several shown, or what was done said.
    Reanswer {
        client: ClientId,
        /// The window it was answered in.
        window: Option<crate::ui::windows::Window>,
        tab: TabId,
        note: String,
    },
    /// Claude's answer to which tab a Slack message belongs in.
    TabSuggested(Box<hand_off::Answered>),
    /// The worktrees of the tabs' repositories, as git lists them, by
    /// repository, and how each repository lands, in words.
    Worktrees(HashMap<PathBuf, Vec<Worktree>>, HashMap<PathBuf, String>),
    /// A worktree's branch counted for Reopen's chosen worktree.
    Counted(PathBuf, views::Counts),
    /// An Inbox ticket read, from its cache file or Linear, or why it
    /// couldn't be (`{"error": why}`); `last` once the read is over.
    InboxTicket {
        ticket: String,
        value: Option<serde_json::Value>,
        last: bool,
    },
    /// An Inbox notification marked read in Linear as its menu closed, or
    /// why it couldn't be.
    InboxRead {
        client: ClientId,
        id: String,
        error: Option<String>,
    },
    /// The note items that name a Calendar event, by its item's id.
    CalendarNotes(String, Vec<calendar::NoteLine>),
    /// The worktrees no tab is in, from wherever they are known; `None`
    /// when the look failed or took too long, so the rows had stay.
    Revived(Option<Vec<Revived>>),
    /// A diagram of the description beside a board, drawn for a theme, or
    /// `None` for one that couldn't be, which stays its text.
    Diagram {
        source: String,
        light: bool,
        image: Result<image::RgbaImage, String>,
    },
    /// What M-j's picker's search of the panes found for a text.
    PanesSearched {
        client: ClientId,
        text: String,
        found: HashMap<TabId, pane_search::Found>,
    },
    /// Haiku's sentence on a turn, by its session and when its prompt was
    /// given; `None` when the run failed.
    Summary {
        session: String,
        turn_at: i64,
        text: Option<String>,
    },
}

/// What the server keeps for mission control across clients.
#[derive(Default)]
pub struct MissionState {
    /// Counts the events that may change what mission control shows (all
    /// but a pane's output, a spinner's turn and a client's keys, which
    /// mission control's own handling accounts for), so a snapshot taken
    /// since stands.
    pub(crate) changes: u64,
    /// Each pane's screen as a card shows it, with the pane's `version`
    /// when it was drawn, so only a pane that has changed is drawn again.
    pub(crate) screens: HashMap<PaneId, (u64, Lines)>,
    pub(crate) spin_pending: bool,
    pub(crate) worktrees: HashMap<PathBuf, Vec<Worktree>>,
    pub(crate) worktrees_at: Option<Instant>,
    pub(crate) worktrees_busy: bool,
    /// How each repository lands, in words, by its main checkout.
    pub(crate) landings: HashMap<PathBuf, String>,
    /// Reopen's chosen worktrees' branches counted, by worktree; one
    /// count at a time (`counting`).
    pub(crate) counts: HashMap<PathBuf, views::Counts>,
    pub(crate) counting: Option<PathBuf>,
    /// The worktrees no tab is in, known elsewhere (`wt-revive --json`).
    pub revived: Vec<Revived>,
    pub(crate) revived_at: Option<Instant>,
    pub(crate) revived_busy: bool,
    /// Your own files' Settings rows, read at most every few seconds.
    pub(crate) own: Option<(Instant, Vec<Item>)>,
    /// When each repository's landing was last worked out from Settings.
    pub(crate) landing_asked: HashMap<String, Instant>,
    /// The diagrams of the descriptions beside the boards, asked for and
    /// drawn.
    pub(crate) diagrams: diagrams::Diagrams,
    /// The note items found for each Calendar event, and when; one read at
    /// a time.
    pub(crate) calendar_notes: HashMap<String, (Instant, Vec<calendar::NoteLine>)>,
    pub(crate) calendar_notes_busy: bool,
    /// The Inbox's tickets as last read, and when each was last asked
    /// for; one read at a time.
    pub(crate) inbox_tickets: HashMap<String, serde_json::Value>,
    pub(crate) inbox_asked: HashMap<String, Instant>,
    pub(crate) inbox_ticket_busy: bool,
    /// What a key does once the mission control it was pressed in is back
    /// in its overlay, for what goes to another view or closes it (Enter
    /// on a notification), which acts on the overlay itself.
    pub(crate) after_key: Option<AfterKey>,
    /// The Slack message and its picture or video each client last played
    /// from the Notifications window, with no mission control to keep it
    /// (`Mission::slack_shown`), so playing again plays the next.
    pub(crate) slack_shown: HashMap<crate::mux::server::ClientId, (String, String)>,
    /// Slack files shown so far, each launch numbered from it
    /// (`Mission::slack_launch`).
    pub(crate) slack_launches: u64,
    /// How many times each client asked Claude which tab a message belongs
    /// in (`hand_off`), so only its latest ask is answered.
    pub(crate) tab_asks: HashMap<crate::mux::server::ClientId, u64>,
    /// Each tab's last turn in a sentence, as Haiku wrote it
    /// (`summary`).
    pub(crate) summaries: summary::Summaries,
    /// The Reopen view's chosen row's last screen as last read, by its
    /// file's name.
    pub(crate) reopen_shot: Option<(String, Arc<crate::usage::shots::Shot>)>,
    /// The sources folded in the Notifications view, by their heading's
    /// name, for every client while the server runs.
    pub(crate) notice_folded: std::collections::HashSet<String>,
}

/// See `MissionState::after_key`.
pub(crate) type AfterKey = Box<dyn FnOnce(&mut crate::mux::server::Server) + Send>;
