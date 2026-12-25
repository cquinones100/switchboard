//! A mission control view as a module of its own: what it is called and
//! where the list of views puts it, the data it shows, how it is drawn,
//! what the list says of it, its items' menus and its own `m` menu, and
//! what those do, all in the one `MissionView` it implements, which
//! `all` lists. The rest of mission control (`render`, `serve`, `choices`,
//! `nav`) asks the view in front through it rather than naming the view,
//! so a view comes and goes with its module, a plugin's included. A
//! plugin's sidebar view, which has none, is drawn as the plain list.

use super::choices::{Choice, Ctx, Do, MenuFacts};
use super::views::{Group, View, ViewId};
use super::{HitBox, Mission};
use crate::items::{Item, ViewData};

use super::render::Image;
use crate::mux::input::Key;
use crate::mux::server::{ClientId, Server};
use crate::sidebar::render::Line;
use crate::ui::kit::Tone;

/// Where a view is drawn: the screen's size, the lines above it already
/// there, and what it adds.
pub struct Canvas<'a> {
    pub cols: usize,
    pub rows: usize,
    pub lines: &'a mut Vec<Line>,
    pub hits: &'a mut Vec<HitBox>,
    pub meters: &'a mut Vec<Image>,
    /// The diagrams it places over its lines (`render::Picture`).
    pub pictures: &'a mut Vec<super::render::Picture>,
}

/// The pane a board shows its chosen item in, beside it from `at` columns
/// (its `share` of them, leaving the board at least `board_min`), else
/// under it, from `board_at` columns: the item's Markdown `field`, read
/// for `place`.
pub struct Beside {
    pub at: usize,
    pub share: usize,
    pub board_min: usize,
    pub board_at: usize,
    pub field: &'static str,
    pub place: &'static str,
}

/// The keys mission control's footer names on a view's list, in the
/// canvas's words: those that move, what Enter and `m` open, and the rest.
pub struct Hints {
    pub moves: &'static [(&'static str, &'static str)],
    pub enter: &'static str,
    pub menu: &'static str,
    pub rest: &'static [(&'static str, &'static str)],
}

impl Default for Hints {
    fn default() -> Self {
        Hints {
            moves: &[("jk", "move")],
            enter: "actions",
            menu: "view actions",
            rest: &[("/", "filter")],
        }
    }
}

/// How a row of the plain list a view draws itself looks: its name's
/// style (bright while chosen), the theme and whether chips draw caps.
pub struct RowLook<'a> {
    pub name: ratatui::style::Style,
    pub theme: &'a crate::ui::Theme,
    pub caps: bool,
}

/// A view's own rows of the plain list (`MissionView::list_rows`).
pub type ListRows = Box<dyn Fn(&Item, &RowLook<'_>) -> Option<super::render::Row>>;

/// What mission control gathers its views for: a picker's (M-j's, M-o's),
/// the views a client keeps while it shows them, and the Notifications
/// view's look.
pub struct Asking<'a> {
    pub picker: bool,
    /// The views a client keeps while it shows them (`stays_while_shown`).
    pub kept: &'a [ViewId],
    pub look: &'a super::notifications_view::NoticeLook,
    /// The Landing view's data, worked out once for it and Autopilot's.
    pub landing: std::cell::OnceCell<Option<ViewData>>,
    /// The Work map's rows, worked out once for it and Reopen's.
    pub work_map: std::cell::OnceCell<Vec<Item>>,
}

impl Asking<'_> {
    /// Whether the client keeps view `id` while it shows it.
    pub fn keeps(&self, id: ViewId) -> bool {
        self.kept.contains(&id)
    }

    /// What is landing, for the Landing view and Autopilot's: `None` while
    /// nothing lands and the client keeps no Landing view.
    pub fn landing(&self, s: &mut Server) -> Option<&ViewData> {
        self.landing
            .get_or_init(|| s.landing_view(self.keeps(super::landing_view::ID)))
            .as_ref()
    }
}

/// What a view does on the server once mission control has closed
/// (`MissionView::closing`).
pub type Then = Box<dyn FnOnce(&mut Server)>;

/// What a view keeps of a client's choice while mission control takes its
/// rows again (`MissionView::before_prepare`).
pub type Kept = Option<Box<dyn std::any::Any>>;

/// One view of mission control.
pub trait MissionView: Sync {
    fn id(&self) -> ViewId;
    /// Its name in the list of views and the header.
    fn title(&self) -> &'static str;
    /// M-p's words for it, after "Mission control: <title>, ".
    fn about(&self) -> &'static str;
    /// More on it than `about`, for the palette's preview.
    fn detail(&self) -> &'static str;
    /// Its tags in M-p: `#github` and `#linear` take it out while that
    /// service is off.
    fn tags(&self) -> &'static [&'static str];
    /// Its group in the list of views and its place there.
    fn place(&self) -> (Group, u8);
    /// Whether M-p has a command opening it (`ViewId::built_in`); not for
    /// a view only a picker shows.
    fn in_palette(&self) -> bool {
        true
    }
    /// What it shows, from what the server already holds; `None` while
    /// it is off.
    fn data(&self, s: &mut Server, asking: &Asking<'_>) -> Option<ViewData>;
    /// Whether it stays in mission control while a client shows it, though
    /// its data says it has nothing (Landing, Autopilot).
    fn stays_while_shown(&self) -> bool {
        false
    }
    /// A board's columns, in their order (the PR and ticket boards).
    fn columns(&self) -> Option<&'static [&'static str]> {
        None
    }
    /// Whether its rows sit under headings the cursor passes over, which a
    /// filter leaves out with nothing under them (`views::grouped`).
    fn grouped(&self) -> bool {
        false
    }
    /// Whether it is drawn as a board that shows where it is by the row
    /// chosen (the group of the chosen key), on a main area `cols` wide:
    /// shown at once beside another view, it keeps that row.
    fn boarded(&self, _v: &View, _m: &Mission, _cols: usize) -> bool {
        false
    }
    /// What the list of views says of it: how many, and in what tone (0
    /// says nothing).
    fn nav(&self, view: &View) -> (usize, Tone);
    /// How the list of views says that count, short where it has no room.
    fn nav_words(&self, n: usize, _short: bool) -> String {
        n.to_string()
    }
    /// What the header says of it after its name.
    fn header_words(&self, _view: &View, _m: &Mission) -> Option<String> {
        None
    }
    /// The keys the footer names on its list.
    fn hints(&self, _v: &View, _m: &Mission) -> Hints {
        Hints::default()
    }
    /// The notifications' source whose notifications are its items
    /// (`notices::view_of`).
    fn notices(&self) -> Option<&'static str> {
        None
    }
    /// Whether its sections stand side by side, where Tab goes section to
    /// section.
    fn side_by_side(&self, _v: &View, _m: &Mission) -> bool {
        false
    }
    /// Whether the cursor follows the chosen item as its rows move.
    fn follows_chosen(&self, _m: &Mission) -> bool {
        false
    }
    /// Its items put in the order a client shows them, by what that
    /// client chose (after the `/` filter).
    fn order(&self, _m: &Mission, _items: &mut Vec<Item>) {}
    /// What it keeps of the client's choice as mission control takes its
    /// rows again (`after_prepare` gets it back).
    fn before_prepare(&self, _m: &Mission) -> Kept {
        None
    }
    /// Its cursor once its rows are taken again, from what
    /// `before_prepare` kept and whether the chosen row was found among
    /// them; true when the chosen row is to be followed once the cursor is
    /// settled (`chosen_moved`).
    fn after_prepare(&self, _m: &mut Mission, _kept: Kept, _chosen_found: bool) -> bool {
        false
    }
    /// What it takes from every view gathered, before the filter, as
    /// mission control puts a client's views together, whether it is in
    /// front or not.
    fn gathered(&self, _m: &mut Mission, _all: &[View]) {}
    /// What it does each time mission control puts a client's views
    /// together, whether it is in front, a cell among several, or neither.
    fn every_prepare(&self, _s: &mut Server, _client: ClientId, _m: &mut Mission) -> Option<Then> {
        None
    }
    /// A spot of its own clicked (a failed check's line, a day of a month):
    /// `Some(true)` presses Enter on it, `Some(false)` takes the view again.
    fn clicked(&self, _m: &mut Mission, _spot: super::Spot) -> Option<bool> {
        None
    }
    /// A picture it shows clicked (`Mission::picture_clicked`).
    fn picture_clicked(&self, _s: &mut Server, _client: ClientId) {}
    /// What it keeps of a client's choice through a notification's "Show it
    /// in" opening on it (`None` with mission control closed), given back
    /// after (`after_show_in`).
    fn before_show_in(&self, _m: Option<&Mission>) -> Kept {
        None
    }
    fn after_show_in(&self, _m: &mut Mission, _kept: Kept) {}
    /// Whether a notification shown in it stays listed until dismissed there.
    fn keeps_shown_in(&self) -> bool {
        false
    }
    /// An item acted on from a menu, whatever was picked, that a view marks
    /// seen (`marks_seen`).
    fn acted(&self, _s: &mut Server, _item: &Item) {}
    /// What it shows a client in place of the filter's usual narrowing
    /// (`views::shown`), from what that client has (a search of the panes).
    fn filtered(
        &self,
        _m: &Mission,
        _v: &View,
        _text: &str,
        _folds: &super::views::Folds,
    ) -> Option<View> {
        None
    }
    /// Its name in the grouped bar.
    fn bar_title(&self) -> &'static str {
        self.title()
    }
    /// The items it shows, what an item's menu and its `m` menu are opened
    /// among.
    fn shown(&self, _m: &Mission, v: &View) -> Vec<Item> {
        v.data.items.clone()
    }
    /// What it does once mission control closes on a client, read from that
    /// client's state before it goes (Slack's messages shown counted seen).
    fn closing(&self, _m: &Mission) -> Option<Then> {
        None
    }
    /// Whether its row `item` stands for its item `id`, which a
    /// notification's "Show it in" chooses.
    fn stands_for(&self, item: &Item, id: &str) -> bool {
        item.id == id
    }
    /// What follows the chosen row once it moved (a click, Tab, a move).
    fn chosen_moved(&self, _m: &mut Mission) {}
    /// Whether an item is chosen for Enter to act on.
    fn has_chosen(&self, m: &Mission, _v: &View) -> bool {
        m.chosen_item().is_some()
    }
    /// Whether a move takes its snapshot again: what is drawn beside the
    /// chosen row comes with it.
    fn moves_prepare(&self, _v: &View) -> bool {
        false
    }
    /// What it asks for while a client shows it, such as a reading only
    /// it needs.
    fn while_shown(&self, _s: &mut Server) {}
    /// What it asks for whenever mission control is open (`picker` M-j's
    /// or M-o's), shown or not.
    fn while_open(&self, _s: &mut Server, _picker: bool) {}
    /// What it asks for before a client showing it in front is drawn.
    fn before_draw(&self, _s: &mut Server, _client: ClientId) {}
    /// What going to it asks again of its source.
    fn came_to(&self, _s: &mut Server) {}
    /// What it shows a client in place of what every client shares, by
    /// what that client chose (another day than today), before the filter.
    fn for_client(&self, _s: &mut Server, _m: &mut Mission, _v: &mut View) {}
    /// What it draws beyond its items while in front, read from the server
    /// into the client's snapshot (`Snapshot`).
    fn extras(&self, _s: &mut Server, _m: &mut Mission) {}
    /// A key pressed with it in front, before anything takes the key.
    fn keyed(&self, _s: &mut Server, _m: &Mission) {}
    fn draw(&self, view: &View, m: &Mission, c: Canvas<'_>);
    /// What it draws in place of the plain list's rows when it is drawn as
    /// a list (`render::list`), after its heading lines; true when it drew
    /// them.
    #[allow(clippy::too_many_arguments)]
    fn rows_in_list(
        &self,
        _v: &View,
        _m: &Mission,
        _cols: usize,
        _rows: usize,
        _top_row: usize,
        _lines: &mut Vec<Line>,
        _hits: &mut Vec<HitBox>,
    ) -> bool {
        false
    }
    /// h and l on its board, where they move between its own sections (a
    /// category, a column); `None` where they do what they do on any list.
    fn side_step(&self, _m: &Mission, _v: &View, _by: isize) -> Option<isize> {
        None
    }
    /// Whether it has a panel of its own the footer's `C-w h l` reaches.
    /// Whether it shows a panel left of its list now (Settings'
    /// categories, Slack's sections), a pane `C-w` and a click reach.
    fn has_panel(&self, _v: &View, _m: &Mission) -> bool {
        false
    }
    fn panel_hint(&self, _m: &Mission) -> bool {
        false
    }
    /// The keys the footer names while its panel has the keys.
    fn panel_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[("jk", "category"), ("Enter", "its options")]
    }
    /// `j` and `k` in its panel: where the cursor goes.
    fn panel_step(&self, _v: &View, cursor: isize, _by: isize) -> isize {
        cursor
    }
    /// Whether its panel chooses the part of its list shown, which the
    /// cursor names, so the list's stop for Tab is where the cursor is.
    fn panel_chooses(&self, _m: &Mission, _v: &View) -> bool {
        false
    }
    /// Whether Space does what Enter does on it, wherever Tab's focus is.
    fn space_is_enter(&self) -> bool {
        false
    }
    /// Whether its `m` menu offers "This view's settings".
    fn offers_its_settings(&self) -> bool {
        true
    }
    /// The pane its board shows its chosen item in, Markdown and all.
    fn beside(&self) -> Option<Beside> {
        None
    }
    /// Part `n` of its chosen row clicked (a blocked card's after line).
    fn part_clicked(&self, _s: &mut Server, _client: ClientId, _n: usize) {}
    /// What `i` says while its pane is in the list's place.
    fn back_label(&self) -> &'static str {
        "Back to the list"
    }
    /// What `i` does on a screen too narrow for its pane beside the list,
    /// in its menu's words, while the pane isn't already in the list's
    /// place.
    fn alone_label(
        &self,
        _m: &Mission,
        _cols: usize,
        _chosen: Option<&Item>,
    ) -> Option<&'static str> {
        None
    }
    /// What Enter does on the chosen item before its menu opens; true when
    /// that was all (a heading's menu of its own, a key only an app has).
    fn enter(&self, _s: &mut Server, _client: ClientId, _m: &Mission, _item: &Item) -> bool {
        false
    }
    /// Its items' menus among the items it shows (`item_choices` where
    /// those don't matter).
    fn item_choices_among(&self, item: &Item, _shown: &[Item], ctx: &Ctx<'_>) -> Vec<Choice> {
        self.item_choices(item, ctx)
    }
    /// What an item's menu is opened among, from what the server holds,
    /// in place of what the view shows.
    fn menu_among(&self, _s: &Server, _shown: &[Item]) -> Option<Vec<Item>> {
        None
    }
    /// Its item's menu's title.
    fn menu_title(&self, item: &Item) -> String {
        item.title.clone()
    }
    /// The notification its item's menu is for, put away after it.
    fn menu_notice(&self, _item: &Item) -> super::serve::Notice {
        None
    }
    /// How many it holds, for the list of views' menu, where that isn't
    /// its rows but its headings.
    fn held(&self, _v: &View) -> Option<usize> {
        None
    }
    /// Whether its chosen row is found again by its source and occurrence,
    /// a heading standing for it once a fold hides it, and it starts at its
    /// top when brought to the front (`at_top`).
    fn chosen_by_source(&self) -> bool {
        false
    }
    /// Where the cursor goes once the view is brought to the front and its
    /// rows are in (`Mission::at_top`).
    fn at_top(&self, _m: &mut Mission) {}
    /// Whether Tab's stops pass over the rows the cursor does (Usage's
    /// that are neither a tab nor a service), as they do among several
    /// views at once.
    fn stops_pass_over(&self) -> bool {
        false
    }
    /// Whether `j` and `k` wrap round off its ends.
    fn wraps(&self) -> bool {
        false
    }
    /// What clearing its filter with Esc does to its cursor.
    fn filter_cleared(&self, _m: &mut Mission) {}
    /// When a row of its plain list happened, at the row's end, where it
    /// says it its own way (`now` the time, `cols` the list's width).
    fn row_when(&self, _item: &Item, _now: &jiff::Zoned, _cols: usize) -> Option<String> {
        None
    }
    /// How it draws the rows of the plain list it lays out its own way
    /// (Notifications' source headings),
    /// worked out once over the rows `shown` in `cols`; a row it gives no
    /// `Row` for is drawn as the list draws one.
    fn list_rows(&self, _shown: &[&Item], _cols: usize) -> Option<ListRows> {
        None
    }
    /// Whether its cell among several views at once, `rows` tall, leaves
    /// `item` out (`grid::hidden`), `today` while it shows today.
    fn hidden_in_cell(&self, _view: &View, _item: &Item, _rows: usize, _today: bool) -> bool {
        false
    }
    /// What a row clicked or right-clicked in any view does to it, before
    /// the view in front hears the click (`clicked`).
    fn row_clicked(&self, _m: &mut Mission) {}
    /// Whether `rows_in_list` draws its rows even with none.
    fn rows_when_empty(&self) -> bool {
        false
    }
    /// Its items' menus, with the tabs and settings they offer from.
    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice>;
    /// What its item's menu shows above its choices.
    fn body(&self, _item: &Item) -> Option<String> {
        None
    }
    /// The item its menu is for, by what the client chose of it (CI's
    /// failed check under its PR).
    fn menu_item(&self, _m: &Mission, item: Item) -> Item {
        item
    }
    /// What opening an item's menu does beyond it.
    fn item_opened(&self, _s: &mut Server, _item: &Item) {}
    /// Whether an item acted on, whatever was picked in its menu, is seen.
    fn marks_seen(&self, _item: &Item) -> bool {
        false
    }
    /// What an item's menu offers beyond `item_choices` from what the
    /// server holds.
    fn menu_more(&self, _s: &Server, _item: &Item, _list: &mut Vec<Choice>) {}
    /// What Enter on an item opens in the macOS app, which draws the view
    /// itself, where a terminal's Enter opens more than `list`, its
    /// `item_choices`, or the item has parts to choose there.
    fn menu_in_the_app(
        &self,
        _s: &Server,
        _facts: &MenuFacts,
        _item: &Item,
        list: Vec<Choice>,
    ) -> Vec<Choice> {
        list
    }
    /// What an item's menu does once closed in the macOS app with `act`
    /// picked.
    fn picked_in_the_app(&self, _s: &mut Server, _client: ClientId, _item: &Item, _act: &Do) {}
    /// Whether column `col` is its panel, where the wheel walks the panel.
    fn panel_at(&self, _m: &Mission, _col: u16) -> bool {
        false
    }
    /// Whether Esc clears a kept filter before it puts the pane beside back.
    fn filter_before_back(&self) -> bool {
        false
    }
    /// Whether a notification from it shows its whole text in its menu.
    fn notice_whole(&self) -> bool {
        false
    }
    /// What a notification from it shows above its menu's choices, when
    /// neither its whole text nor what the view shows of its item.
    fn notice_body(&self, _item: &Item) -> Option<String> {
        None
    }
    /// Whether its items' menus keep their keys, unshown.
    fn menu_keyed(&self) -> bool {
        false
    }
    /// What the notifications' history says an option of an item's menu
    /// led to, when not the option's own words.
    fn said(&self, _act: &str) -> Option<&'static str> {
        None
    }
    /// What the phone does with an option of an item's menu of its own
    /// (`Do::View`, `remote::views::kind_of`); `None` leaves it out there.
    /// The phone does such an option itself (`Go`, `Open`, `Copy`), never
    /// runs it on the computer, since `act` runs with a client's mission.
    fn phone_kind(&self, _act: &str) -> Option<crate::remote::views::Kind> {
        None
    }
    /// What an option of an item's menu does (`Do::View`), with what to
    /// say after.
    fn act(&self, s: &mut Server, client: ClientId, item: &str, act: &str) -> Option<String>;
    /// What its `m` menu does over all it shows (`items` all it holds,
    /// `shown` what it shows now), first in the menu, each of the actions
    /// every view shares (`view_acts::Whole`), with what the server knows
    /// beyond the view.
    fn whole_acts(
        &self,
        _items: &[Item],
        _shown: &[Item],
        _f: &super::view_acts::Facts,
    ) -> Vec<(String, super::view_acts::Whole)> {
        Vec::new()
    }
    /// Its own options in its `m` menu: each label and what it does.
    fn view_acts(&self, _s: &Server, _m: &Mission) -> Vec<(String, &'static str)> {
        Vec::new()
    }
    /// What an option of its `m` menu does (`view_acts`), mission control
    /// taking the view again after.
    fn view_act(&self, _s: &mut Server, _client: ClientId, _act: &str) {}

    /// Whether an option of its menus (`act`, `view_act`) does its work
    /// without mission control's own state but what `Server::own_mission`
    /// has of the app's (the time, Reminders' day and the chosen item), so the macOS app,
    /// which draws the view itself, offers it too.
    fn acts_in_the_app(&self, _act: &str) -> bool {
        false
    }

    /// A key of its own while it is in front; true when it took it.
    fn key(&self, _s: &mut Server, _client: ClientId, _m: &mut Mission, _k: Key) -> bool {
        false
    }
}

/// Every view with a module of its own, in the order mission control
/// gathers them, which `v` and a view's name typed go by (the bar sorts
/// them by `place`).
pub fn all() -> &'static [&'static dyn MissionView] {
    &[
        &super::notifications_view::NotificationsView,
        &super::work_map_view::WorkMapView,
        #[cfg(feature = "routines")]
        &crate::routines::mission_view::RoutinesView,
        &crate::usage::resources_view::ResourcesView,
        &crate::day::calendar_view::CalendarView,
        &super::reminders::RemindersView,
        &crate::day::slack_view::SlackView,
        &crate::usage::reopen_view::ReopenView,
        &super::board_view::PrsView,
        &super::ci_view::CiView,
        &super::landing_view::LandingView,
        &crate::autopilot::mission_view::AutopilotView,
        &super::board_view::TicketsView,
        &super::inbox_view::InboxView,
        &crate::usage::usage_view::UsageView,
        &super::keys_view::KeysView,
        &super::settings_view::SettingsView,
    ]
}

/// The module of view `id`, once it has one.
pub fn of(id: ViewId) -> Option<&'static dyn MissionView> {
    all().iter().copied().find(|v| v.id() == id)
}

/// The module whose items are the notifications of `source`.
pub fn of_notices(source: &str) -> Option<&'static dyn MissionView> {
    all().iter().copied().find(|v| v.notices() == Some(source))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_are_gathered_in_the_order_a_typed_name_goes_by() {
        // A typed name takes the first view it begins: `v` then `s` goes
        // to Slack, not Settings, and `r` to Routines, not Resources.
        let titles: Vec<&str> = all().iter().map(|v| v.title()).collect();
        let mut want = vec!["Notifications", "Work map"];
        if cfg!(feature = "routines") {
            want.push("Routines");
        }
        want.extend([
            "Resources",
            "Calendar",
            "Reminders",
            "Slack",
            "Reopen",
            "PRs",
            "CI",
            "Landing",
            "Autopilot",
            "Tickets",
            "Inbox",
            "Usage",
            "Keys",
            "Settings",
        ]);
        assert_eq!(titles, want);
    }
}
