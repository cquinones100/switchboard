//! The Notifications view (`MissionView`): the notifications the sidebar
//! shows, or with the history on every one of the last two weeks, by day
//! or by where each comes from (`history`); a notification's menu its
//! item's menu in the view it came from, put away after what is picked; a
//! source's heading folding it or dismissing its notifications; the
//! history's kinds as keycaps, and the sidebar leading to a notification
//! or a source in it.

use super::choices::{self, Choice, Ctx, Do};
use super::history;
use super::mission_view::{Asking, Canvas, MissionView};
use super::render::{Row, fg};
use super::serve::Notice;
use super::tabs_view::rows_bar;
use super::views::{self, Group, View, ViewId};
use super::{Focus, HitBox, Mission, Opening, Spot};
use crate::items::State;
use crate::items::{Item, ViewData};
use crate::mux::server::{ClientId, Server};
use crate::sidebar::history::Sidebar;
use crate::sidebar::render::Line;
use crate::sidebar::text::{self, width};
use crate::ui::kit::{self, Mark, Tone};
use crate::ui::{Confirm, Menu, MenuOption};
use crate::{settings, util};
use ratatui::style::Style;
use ratatui::text::Span;

/// The sidebar's notifications, each one whole.
pub const ID: ViewId = ViewId::new("notifications");

/// Its `m` menu's options: every notification shown dismissed, and the
/// history narrowed to a kind by its key (1 every kind).
const DISMISS_SHOWN: &str = "dismiss-shown";
const KINDS: [&str; 7] = [
    "kind-1", "kind-2", "kind-3", "kind-4", "kind-5", "kind-6", "kind-7",
];

pub struct NotificationsView;

impl MissionView for NotificationsView {
    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Notifications"
    }

    fn about(&self) -> &'static str {
        "the sidebar's notifications, each one whole"
    }

    fn detail(&self) -> &'static str {
        "With Settings' \"Group notifications by source\" (notices_grouped) on, under a heading for where each comes from, the newest source first, Enter opening one's actions or a heading's (fold it, dismiss it); off, by day, or one by one without the history. With \"Notifications' history\" (notification_history) on, every one of the last two weeks, with what it led to. Settings' \"Notifications\" (sidebar_notifications)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "notifications"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Day, 4)
    }

    fn data(&self, s: &mut Server, asking: &Asking<'_>) -> Option<ViewData> {
        s.notifications_data(asking.look)
    }

    /// By source, its notifications whatever is folded or split.
    fn nav(&self, view: &View) -> (usize, crate::ui::kit::Tone) {
        let held = history::held(&view.data.items).unwrap_or_else(|| {
            view.data
                .items
                .iter()
                .filter(|i| !views::is_header(i))
                .count()
        });
        (held, crate::ui::kit::Tone::Accent)
    }

    /// By source, its sources' counts, a folded one's too.
    fn held(&self, v: &View) -> Option<usize> {
        history::held(&v.data.items)
    }

    fn grouped(&self) -> bool {
        true
    }

    /// By source, a new notification reorders the sources: the cursor
    /// stays on its heading or its notification (not while its filter is
    /// typed, each letter of which starts the list again from the first
    /// row it finds).
    fn follows_chosen(&self, m: &Mission) -> bool {
        settings::is_on(settings::Key::NOTICES_GROUPED)
            && !m.filter.as_ref().is_some_and(|f| f.is_open())
    }

    /// The chosen notification is found by its source, its heading
    /// standing for it once a fold hides its row; just brought to the
    /// front, it starts on its newest.
    fn chosen_by_source(&self) -> bool {
        true
    }

    fn at_top(&self, m: &mut Mission) {
        to_newest_notice(m);
    }

    /// Off its ends it wraps round.
    fn wraps(&self) -> bool {
        true
    }

    /// By source, from its top again, on its first notification, as a
    /// filter's edit leaves it.
    fn filter_cleared(&self, m: &mut Mission) {
        if m.snap.notices_grouped {
            m.cursor = 0;
            m.at_top = true;
        }
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        super::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
    }

    /// The history, by day or by source, with its keycaps.
    #[allow(clippy::too_many_arguments)]
    fn rows_in_list(
        &self,
        view: &View,
        m: &Mission,
        cols: usize,
        rows: usize,
        top_row: usize,
        lines: &mut Vec<Line>,
        hits: &mut Vec<HitBox>,
    ) -> bool {
        let Some(counts) = m.snap.notice_counts.as_ref() else {
            return false;
        };
        history_board(view, counts, cols, rows, m, top_row, lines, hits);
        true
    }

    /// When each came, its day too once the list is wide enough.
    fn row_when(&self, item: &Item, now: &jiff::Zoned, cols: usize) -> Option<String> {
        Some(notice_when(item, now, cols >= DATED_FROM))
    }

    /// Its kinds' keycaps, over the history by day.
    fn keycaps(&self, m: &Mission) -> usize {
        if kinds_shown(m) { 7 } else { 0 }
    }

    fn press_keycap(&self, m: &mut Mission, key: usize) {
        choose_kind(m, key);
    }

    /// A source's heading, open or folded, and a sub-heading under one.
    fn list_rows(&self, _shown: &[&Item], _cols: usize) -> Option<super::mission_view::ListRows> {
        Some(Box::new(|item, look| {
            let part = history::is_part(item);
            if history::group_heading(item).is_none() && !part {
                return None;
            }
            let theme = look.theme;
            let mut row = Row::default();
            if part {
                row.put(format!("   {}", item.title), fg(theme.dim));
            } else {
                let folded = history::folded(item);
                row.put(if folded { " ▸ " } else { " ▾ " }, fg(theme.dim))
                    .put(item.title.to_uppercase(), super::render::bold(theme.dim));
            }
            // Under a filter its rows are the matches, not its count.
            if !history::under_filter(item) {
                let count = item.data.get("count").and_then(serde_json::Value::as_u64);
                row.put(format!(" {}", count.unwrap_or(0)), fg(theme.faint));
            }
            if history::folded(item) {
                row.put("   folded", fg(theme.faint));
            }
            Some(row)
        }))
    }

    /// What a kept notification led to and whether the sidebar still shows
    /// it.
    fn row_detail(&self, item: &Item) -> Option<String> {
        let (sidebar, led_to) = history::notice_of(item)?;
        let said: Vec<_> = [led_to, sidebar]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        Some(said.join(" · "))
    }

    /// The rows in place of the list's even with none.
    fn rows_when_empty(&self) -> bool {
        true
    }

    /// The history's Enter: a source's heading's menu, a day's fold
    /// unfolded, a kept notification's menu; a source's heading's menu and
    /// nothing for a sub-heading without it.
    fn enter(&self, s: &mut Server, client: ClientId, m: &Mission, item: &Item) -> bool {
        if history_here(m) {
            s.notice_enter(client, item.clone());
            return true;
        }
        if let Some(group) = history::group_heading(item) {
            s.notice_group_menu(client, group, item);
            return true;
        }
        history::is_part(item)
    }

    fn item_choices(&self, _item: &Item, _ctx: &Ctx<'_>) -> Vec<Choice> {
        Vec::new()
    }

    fn item_choices_among(&self, item: &Item, shown: &[Item], ctx: &Ctx<'_>) -> Vec<Choice> {
        choices::notice_choices(item, shown, ctx)
    }

    /// Every one the sidebar shows, which its menu dismisses as the view's
    /// own menu does, whatever the view lists beside it.
    fn menu_among(&self, s: &Server, _shown: &[Item]) -> Option<Vec<Item>> {
        Some(s.sidebar_notice_items())
    }

    /// What its item's view shows of it.
    fn body(&self, item: &Item) -> Option<String> {
        notice_body(item)
    }

    fn menu_title(&self, item: &Item) -> String {
        menu_title(item)
    }

    /// It is dismissed after whatever is picked in its menu.
    fn menu_notice(&self, item: &Item) -> Notice {
        notice_for(item, true)
    }

    /// As its own view has it.
    fn marks_seen(&self, item: &Item) -> bool {
        own_of(item).is_some_and(|(own, item)| own.marks_seen(&item))
    }

    /// What its own view adds to its menu (a Slack message's picture).
    fn menu_more(&self, s: &Server, item: &Item, list: &mut Vec<Choice>) {
        if let Some((own, item)) = own_of(item) {
            own.menu_more(s, &item, list);
        }
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }

    /// Every notification shown dismissed; with the history by day, a kind
    /// shown alone.
    fn view_acts(&self, _s: &Server, m: &Mission) -> Vec<(String, &'static str)> {
        use crate::sidebar::history::Kind;
        let mut out = vec![(
            "Dismiss every notification shown".to_string(),
            DISMISS_SHOWN,
        )];
        // The view lists only what the sidebar shows, or by source, whose
        // headings take the kinds' place: no kinds.
        if m.snap.notice_counts.is_some() && !m.snap.notices_grouped {
            for (key, act) in (1..=7).zip(KINDS) {
                let name = Kind::of_key(key).map_or("All", Kind::name);
                let label = if key == 1 {
                    "Show every kind".to_string()
                } else {
                    format!("Show only {name}")
                };
                if key != m.notice_kind {
                    out.push((label, act));
                }
            }
        }
        out
    }

    fn view_act(&self, s: &mut Server, client: ClientId, act: &str) {
        if act == DISMISS_SHOWN {
            return dismiss_shown(s, client);
        }
        if let Some(key) = KINDS.iter().position(|k| *k == act)
            && let Some(m) = s.mission_mut(client)
        {
            choose_kind(m, key + 1);
            m.taken_at = None;
        }
    }
}

/// A notification's own view, and its item as that view has it.
fn own_of(item: &Item) -> Option<(&'static dyn MissionView, Item)> {
    let (source, id) = choices::notice_of(item);
    let own = super::mission_view::of(crate::sidebar::notices::view_of(&source)?)?;
    let mut mine = item.clone();
    mine.id = id;
    Some((
        own,
        crate::sidebar::notices::as_its_view_has_it(&source, &mine),
    ))
}

/// What a notification's menu shows above its choices: its own view's
/// words for it, its whole text where that view says so.
fn notice_body(item: &Item) -> Option<String> {
    let (source, id) = choices::notice_of(item);
    let mut own = item.clone();
    own.id = id;
    let whole = || Some(choices::whole(item)).filter(|b| !b.is_empty());
    match crate::sidebar::notices::view_of(&source) {
        Some(view)
            if let Some(body) = super::mission_view::of(view).and_then(|v| v.notice_body(item)) =>
        {
            Some(body).filter(|b| !b.is_empty())
        }
        Some(view) if super::mission_view::of(view).is_some_and(|v| v.notice_whole()) => whole(),
        Some(view) => choices::item_body(
            &view,
            &crate::sidebar::notices::as_its_view_has_it(&source, &own),
        ),
        None => whole(),
    }
}

/// What a source's heading's menu does.
enum GroupAct {
    Fold(String, bool),
    Dismiss(String, Vec<String>),
    DismissShown,
}

/// A source of the view folded to its heading, or unfolded, for every
/// client, the cursor staying on its heading.
fn fold_group(s: &mut Server, client: ClientId, group: String, fold: bool) {
    if fold {
        s.mission.notice_folded.insert(group);
    } else {
        s.mission.notice_folded.remove(&group);
    }
    // Every client's view lists it so, each taking its rows again.
    s.mission_changed();
    s.mission_prepare(client);
    s.mission_redraw();
}

/// A day of the history unfolded, on its first notification, under its
/// heading.
fn unfold(s: &mut Server, client: ClientId, day: String) {
    if let Some(m) = s.mission_mut(client) {
        m.unfolded.insert(day);
        m.cursor += 1;
        m.taken_at = None;
    }
    s.mission_prepare(client);
    s.mission_redraw();
}

/// Every notification the sidebar shows put away, as dismissing each alone
/// would.
fn dismiss_shown(s: &mut Server, client: ClientId) {
    match choices::dismiss_all(&s.sidebar_notice_items()) {
        Some(all) => s.mission_do(client, all, ""),
        None => s.mission_note(client, "Nothing in the sidebar to dismiss."),
    }
}

/// Every notification of a source the sidebar shows dismissed, after a
/// yes, while they are still the ones its menu opened on (their words,
/// `notice_group_words`).
fn dismiss_group(s: &mut Server, client: ClientId, group: String, opened_on: Vec<String>) {
    let server = s;
    let Some(Do::DismissAll(every_one)) = choices::dismiss_all(&server.notice_group_shown(&group))
    else {
        server.mission_note(client, format!("Nothing of {group} to dismiss."));
        return;
    };
    let n = every_one.len();
    let s = if n == 1 { "" } else { "s" };
    // What it leaves, a suggestion being put away from its own
    // menu, so the sidebar's count and the question's agree.
    let left = server.notice_group_shown(&group).len().saturating_sub(n);
    let kept = match left {
        0 => String::new(),
        1 => " Its suggestion stays.".to_string(),
        _ => format!(" Its {left} suggestions stay."),
    };
    // What was asked about, its words and time too, which a yes
    // dismisses only while it is still what the source shows;
    // else it dismisses nothing, so a change is seen first.
    let asked = server.notice_group_words(&group);
    // Changed since its menu opened: the menu described others.
    if asked != opened_on {
        server.say(
            Some(client),
            &format!("{group} changed while its menu was open: nothing dismissed."),
        );
        return;
    }
    server.ask(
        client,
        Confirm::new(format!("Dismiss {n} notification{s} in {group}?{kept}")),
        move |server, client, yes| {
            if !yes {
                return;
            }
            // Dismissed as the source holds them now, by what a
            // refresh filled in since (a Slack thread's root).
            let now = choices::dismiss_all(&server.notice_group_shown(&group));
            if let (true, Some(now)) = (server.notice_group_words(&group) == asked, now) {
                server.mission_do(client, now, "");
            } else {
                // Not what was asked about: nothing dismissed, the
                // change left to be seen first.
                server.say(
                    Some(client),
                    &format!("{group} changed while you were asked: nothing dismissed."),
                );
            }
        },
    );
}

/// A kept notification's `Notice`: put away after only while the sidebar
/// still shows it.
pub(crate) fn kept_notice(item: &Item) -> Notice {
    notice_for(item, history::shown(item))
}

/// The notification a menu of the Notifications view is for, put away
/// after what is picked when `dismiss` says so and its kind is one
/// dismissing puts away (`choices::dismisses`): a suggestion is recorded
/// too, though its own choices say what becomes of it.
pub(crate) fn notice_for(item: &Item, dismiss: bool) -> Notice {
    let (source, id) = choices::notice_of(item);
    if source.is_empty() {
        return None;
    }
    let dismiss = dismiss && choices::dismisses(item).is_some();
    let mut own = item.clone();
    own.id = id;
    Some((source, own, dismiss))
}

/// Whether a row of the Notifications view's history is a notification,
/// not a day's heading or a fold.
pub(crate) fn is_a_notice(item: &Item) -> bool {
    history::notice_of(item).is_some()
}

/// How a client looks at the Notifications view, for its rows: the kind
/// its keycaps chose, the days it unfolded, and how many rows fit before a
/// day folds.
pub struct NoticeLook {
    kind: usize,
    unfolded: std::collections::HashSet<String>,
    screenful: usize,
    /// A filter's text is on, which looks through every source, folded or
    /// not.
    whole: bool,
    /// Whether the Notifications view is in front (or a cell of several
    /// views at once): else its rows are only counted, not copied whole.
    shown: bool,
    /// That filter's text, which the list by source keeps only the matches
    /// of before it orders the sources, so they stand by their newest
    /// match.
    text: String,
    /// How many of the newest notifications the list by source holds: a
    /// phone's screenful for the phone, every one in mission control.
    most: usize,
}

impl NoticeLook {
    /// The rows its own filter finds, all of them with none on.
    fn matches(&self, mut rows: Vec<Item>) -> Vec<Item> {
        if !self.whole || self.text.trim().is_empty() {
            return rows;
        }
        // What a sub-heading names it by (a repository's whole name, a
        // conversation) is found by a filter too.
        for row in &mut rows {
            let source = row.id.split_once('\t').map_or("", |(s, _)| s).to_string();
            // (The name a sub-heading shows, of a row in a part, never an id
            // it groups by: a Slack row's place, else nothing.)
            let in_a_part = crate::sidebar::notices::part_of(&source, row).is_some();
            let part = match source.as_str() {
                _ if !in_a_part => String::new(),
                "slack" => row
                    .data
                    .get("where")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                _ => crate::sidebar::notices::part_name(&source, row).unwrap_or_default(),
            };
            if part.is_empty() || !row.data.is_object() {
                continue;
            }
            let had = row
                .data
                .get("search")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            row.data["search"] = serde_json::Value::String(format!("{had} {part}"));
        }
        let words = views::Words::new(&self.text.trim().to_lowercase());
        rows.into_iter()
            .filter(|r| words.find(&views::search_text(r)))
            .collect()
    }
}

/// A notification's title as its menu says it: a meeting's without the
/// sidebar's hint that Enter joins it, which isn't this menu's first choice.
pub(crate) fn menu_title(item: &Item) -> String {
    if item.id.starts_with("meeting\t") {
        crate::sidebar::notices::without_join_hint(&item.title)
    } else {
        item.title.clone()
    }
}

/// A notification as a dismissal question asked about it, so one changed
/// in place under its id counts as changed.
fn notice_words(item: &Item) -> String {
    // What it says, when and what it leads to, but not its data, which a
    // source fills in after listing it (a Slack thread's replies), nor a
    // meeting's title, which counts down the minutes to it: neither is a
    // change to what was asked about.
    let mut item = item.clone();
    item.data = serde_json::Value::Null;
    if item.id.starts_with("meeting\t") {
        item.title.clear();
        item.lines.clear();
    }
    serde_json::to_string(&item).unwrap_or_default()
}

impl NoticeLook {
    /// How client `m` looks at it, its filter `text` typed.
    pub(crate) fn of(m: &Mission, text: &str) -> NoticeLook {
        let here = m.current().is_some_and(|v| v.id == ID);
        NoticeLook {
            kind: m.notice_kind,
            unfolded: m.unfolded.clone(),
            // A text filter looks through every day, folded or not.
            screenful: if text.is_empty() {
                (m.laid().1 as usize).saturating_sub(8).max(6)
            } else {
                usize::MAX
            },
            // Only a filter that is this view's own: one typed in a view
            // shown beside it leaves its folds.
            whole: !text.is_empty() && (m.grid.is_none() || here),
            shown: here || m.grid_has("notifications"),
            text: text.to_string(),
            most: usize::MAX,
        }
    }

    /// How the list of views counts it: every kind, its rows only counted.
    pub(crate) fn counted() -> NoticeLook {
        NoticeLook {
            shown: false,
            ..NoticeLook::every(usize::MAX)
        }
    }

    /// Every kind, no day unfolded, and `screenful` rows before a day
    /// folds: how a client with no keycaps of its own (the phone) looks.
    pub(crate) fn every(screenful: usize) -> NoticeLook {
        NoticeLook {
            kind: 0,
            unfolded: Default::default(),
            screenful,
            whole: true,
            shown: true,
            text: String::new(),
            most: screenful,
        }
    }
}

/// The Notifications view by source, just brought to the front
/// (`Mission::at_top`), starts on its newest notification, under the first
/// heading, as it does under a day's, so Enter acts on it; a heading the
/// cursor was moved to keeps it.
pub(crate) fn to_newest_notice(m: &mut Mission) {
    if !m.at_top || m.cursor != 0 {
        return;
    }
    let Some(items) = m.current().filter(|v| v.id == ID).map(|v| &v.data.items) else {
        return;
    };
    // Its rows not come yet: the choice waits for them.
    if !items
        .first()
        .is_some_and(|i| history::group_heading(i).is_some())
    {
        return;
    }
    // The newest listed, past a folded source's heading; a view with every
    // source folded stays on its first heading. Once, either way: a later
    // fold or unfold from another client leaves the cursor on its heading.
    // The newest by its time, the first listed of equal ones: a split
    // source lists its parts first, which may hold older ones.
    let first = items
        .iter()
        .enumerate()
        .filter(|(_, i)| !views::is_header(i) && !history::is_part(i))
        .min_by_key(|(at, i)| (std::cmp::Reverse(i.time.unwrap_or(i64::MIN)), *at))
        .map(|(at, _)| at);
    m.at_top = false;
    if let Some(first) = first {
        m.cursor = first as isize;
    }
}

/// Whether the Notifications view in front shows the history with its
/// keycaps (UX 2.0).
pub(crate) fn kinds_shown(m: &Mission) -> bool {
    history_here(m) && !m.snap.notices_grouped
}

/// Whether the Notifications view in front shows the history, by day.
pub(crate) fn history_here(m: &Mission) -> bool {
    m.snap.notice_counts.is_some() && m.current().is_some_and(|v| v.id == ID)
}

/// The Notifications view narrowed to a kind's notifications by its key
/// (1 all), from the top.
pub(crate) fn choose_kind(m: &mut Mission, key: usize) {
    m.notice_kind = key;
    m.cursor = 0;
    // By source, on the newest of what the kind lists.
    m.at_top = true;
}

impl Server {
    /// The view's rows: with the history on, every notification of the last
    /// two weeks, by day or by source; else what the sidebar shows, one by
    /// one, in the order of their kinds; none with the notifications off.
    pub(crate) fn notifications_data(&mut self, look: &NoticeLook) -> Option<ViewData> {
        if Self::notice_history_on() {
            let entries = self.notice_history.newest_first();
            let tz = jiff::tz::TimeZone::system();
            let today = util::local_now().date();
            let kind = crate::sidebar::history::Kind::of_key(look.kind);
            let items = if settings::is_on(settings::Key::NOTICES_GROUPED) {
                history::grouped(
                    look.matches(
                        entries
                            .iter()
                            // Every kind: by source, the headings take the
                            // kinds' place.
                            .take(look.most)
                            .map(|e| {
                                // A folded source's rows only counted, so
                                // not copied whole (a filter folds none).
                                let group = crate::sidebar::notices::group_name(&e.source);
                                let mut row = if !look.shown && look.text.trim().is_empty()
                                    || !look.whole && self.mission.notice_folded.contains(group)
                                {
                                    history::folded_row_of(e)
                                } else {
                                    history::row_of(e)
                                };
                                // One still shown whose words changed since
                                // it came ranks by the change, as the
                                // sidebar has it.
                                let changed = self
                                    .notice_changed
                                    .get(&(e.source.clone(), e.id.clone()))
                                    .and_then(|(_, _, changed)| *changed);
                                if let Some(changed) = changed
                                    && e.sidebar == Sidebar::Shown
                                    && changed > e.at
                                {
                                    row.time = Some(changed);
                                }
                                row
                            })
                            .collect(),
                    ),
                    &self.mission.notice_folded,
                    look.whole,
                )
            } else {
                history::rows(&entries, kind, &look.unfolded, today, &tz, look.screenful)
            };
            let data = ViewData {
                items,
                empty: Some("No notifications in the last two weeks.".into()),
                at: Some(1),
                ..ViewData::default()
            };
            Some(data)
        } else if settings::is_on(settings::Key::SIDEBAR_NOTIFICATIONS) {
            // One by one, in the order of their kinds, as the sidebar and
            // the Notifications window have them.
            let me = &*self;
            let items: Vec<Item> = me
                .notice_lists()
                .into_iter()
                .flat_map(|(source, items)| {
                    items.iter().map(move |i| {
                        let mut item = me.notice_dated(source, i);
                        item.id = format!("{source}\t{}", i.id);
                        item
                    })
                })
                .collect();
            let items = if settings::is_on(settings::Key::NOTICES_GROUPED) {
                history::grouped(look.matches(items), &self.mission.notice_folded, look.whole)
            } else {
                items
            };
            let data = ViewData {
                items,
                empty: Some("No notifications.".into()),
                at: Some(1),
                ..ViewData::default()
            };
            Some(data)
        } else {
            None
        }
    }

    /// Mission control on its Notifications view, the cursor on the
    /// notification `id` of `source` where the view lists it, and its menu
    /// open over it, as the sidebar leads to it with the Notifications
    /// window off: nothing picked yet, and never a view that doesn't show it
    /// (its history lists what the sidebar shows only once written).
    pub(crate) fn mission_on_notice(&mut self, client: ClientId, source: &str, id: &str) {
        // Its source unfolded, so the view lists it.
        if settings::is_on(settings::Key::NOTICES_GROUPED)
            && self
                .mission
                .notice_folded
                .remove(crate::sidebar::notices::group_name(source))
        {
            self.mission_changed();
        }
        self.open_mission(client, Opening::View("notifications".into()));
        let wanted = (source.to_string(), id.to_string());
        if let Some(m) = self.mission_mut(client)
            && let Some(at) = m.current().filter(|v| v.id == ID).and_then(|v| {
                v.data
                    .items
                    .iter()
                    .position(|i| choices::notice_of(i) == wanted)
            })
        {
            m.cursor = at as isize;
            m.at_top = false;
        }
        self.mission_redraw();
        // A kind's row names its first notification.
        let item = self
            .notices
            .get(source)
            .and_then(|items| items.iter().find(|i| i.id == id).or(items.first()))
            .cloned();
        if let Some(mut item) = item {
            item.id = format!("{source}\t{}", item.id);
            self.notice_menu(client, item);
        }
    }

    /// Mission control on its Notifications view, the cursor on a source's
    /// heading where the view lists it, as the sidebar's line for that
    /// source leads to it.
    /// Whether the view lists that source: not one whose notifications the
    /// history no longer keeps.
    pub(crate) fn mission_on_notice_group(&mut self, client: ClientId, group: &str) -> bool {
        self.open_mission(client, Opening::View("notifications".into()));
        let mut found = false;
        if let Some(m) = self.mission_mut(client)
            && let Some(at) = m.current().filter(|v| v.id == ID).and_then(|v| {
                v.data
                    .items
                    .iter()
                    .position(|i| history::group_heading(i) == Some(group))
            })
        {
            m.cursor = at as isize;
            m.at_top = false;
            found = true;
        }
        self.mission_redraw();
        found
    }

    /// A source's heading's menu in the Notifications view, the view opened
    /// on it, as a right click on its line in the sidebar opens it; whether
    /// the view lists that source.
    pub(crate) fn mission_notice_group_menu(&mut self, client: ClientId, group: &str) -> bool {
        if !self.mission_on_notice_group(client, group) {
            return false;
        }
        let heading = self
            .mission_mut(client)
            .and_then(|m| m.chosen_item().cloned());
        if let Some(heading) = heading {
            self.notice_group_menu(client, group, &heading);
        }
        true
    }

    /// A notification's menu, over whatever is in front (the Notifications
    /// window's Enter), as its row in the Notifications view opens it.
    /// `item.id` is `<source>\t<id>`, as that view gives it.
    pub(crate) fn notice_menu(&mut self, client: ClientId, item: Item) {
        self.item_menu(client, &ID, item, &[]);
    }

    /// Enter in the Notifications view's history: on a fold, its day
    /// unfolded, the cursor on its first notification; on a notification,
    /// its menu (`notice_menu_choices`), what Enter did before it first.
    pub(crate) fn notice_enter(&mut self, client: ClientId, item: Item) {
        if let Some(group) = history::group_heading(&item) {
            self.notice_group_menu(client, group, &item);
            return;
        }
        if let Some(day) = history::fold_of(&item) {
            let day = day.to_string();
            let menu = Menu::new(item.title.clone(), vec![MenuOption::new("Show them")]);
            self.choose(client, menu, move |server, client, chose| {
                if chose == Some(0) {
                    unfold(server, client, day);
                }
            });
            return;
        }
        if is_a_notice(&item) {
            self.notice_entry_menu(client, item);
        }
    }

    /// A Notifications view row's menu and the notification it puts away,
    /// as mission control opens it, for a menu opened with no client (the
    /// phone): with the history on, a notification's row through
    /// `notice_menu_choices` and `kept_notice`, none for a fold or a row
    /// whose service is off; else the notification's own menu, put away
    /// after what is picked.
    #[cfg(feature = "phone")]
    pub(crate) fn notice_row_menu(&self, item: &Item) -> Option<(Vec<Choice>, Notice)> {
        if !Self::notice_history_on() {
            let list = self.item_choices(&ID, item, &[]);
            return Some((list, notice_for(item, true)));
        }
        if !is_a_notice(item) {
            return None;
        }
        let (source, _) = choices::notice_of(item);
        let service = match source.as_str() {
            "prs" => Some(settings::Key::GITHUB),
            "inbox" => Some(settings::Key::LINEAR),
            _ => None,
        };
        if service.is_some_and(|key| !settings::is_on(key)) {
            return None;
        }
        Some((self.notice_menu_choices(item), kept_notice(item)))
    }

    /// The words and times of what a source's dismissal would dismiss,
    /// sorted, since the window's order may change meanwhile: a dismissal
    /// goes ahead only while they are what was shown.
    fn notice_group_words(&self, group: &str) -> Vec<String> {
        let mut words: Vec<String> = self
            .notice_group_shown(group)
            .into_iter()
            .filter(|i| choices::dismisses(i).is_some())
            .map(|i| notice_words(&i))
            .collect();
        words.sort();
        words
    }

    /// Enter on a source's heading (board 116): folding it first, so Enter
    /// twice folds it and unfolds it again, then dismissing every one of its
    /// notifications the sidebar shows, which asks first.
    pub(crate) fn notice_group_menu(&mut self, client: ClientId, group: &str, heading: &Item) {
        let count = heading
            .data
            .get("count")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let folded = history::folded(heading);
        let shown = self.notice_group_shown(group).len();
        let fold = if folded {
            format!("Unfold {group}")
        } else {
            format!("Fold {group}")
        };
        // Under a filter a heading has no menu, by a key or a click: every
        // source is listed whole there, and its dismissal would reach the
        // notifications the filter hides.
        if history::under_filter(heading) {
            return;
        }
        let mut list = vec![(fold, GroupAct::Fold(group.to_string(), !folded))];
        // (Only while one of them can be: a suggestion is put away from
        // its own menu.)
        let words = self.notice_group_words(group);
        if !words.is_empty() {
            list.push((
                format!("Dismiss every notification in {group}"),
                GroupAct::Dismiss(group.to_string(), words),
            ));
        }
        // Then every source's, as every notification's menu ends.
        if choices::dismiss_all(&self.sidebar_notice_items()).is_some() {
            list.push((
                "Dismiss every notification shown".to_string(),
                GroupAct::DismissShown,
            ));
        }
        let options: Vec<MenuOption> = list.iter().map(|(l, _)| MenuOption::new(l)).collect();
        let s = if count == 1 { "" } else { "s" };
        // How many the sidebar still shows and when the newest came, as
        // board 116 says them under its title.
        let now = util::local_now();
        let newest = heading
            .data
            .get("newest")
            .and_then(serde_json::Value::as_i64)
            .map(|ms| crate::ui::when::notice(ms, &now))
            .filter(|w| !w.is_empty())
            .map(|w| format!(" · newest {w}"))
            .unwrap_or_default();
        let menu = Menu::new(format!("{group} · {count} notification{s}"), options)
            .body(format!("{shown} in the sidebar{newest}"));
        self.choose(client, menu, move |server, client, chose| {
            let Some((_, act)) = chose.and_then(|i| list.into_iter().nth(i)) else {
                return;
            };
            // A choice taken: keys typed ahead after it are dropped, so the
            // question it opens isn't answered unseen.
            if let Some(at) = server.clients.get_mut(&client) {
                at.options_taken = at.options_taken.wrapping_add(1);
            }
            match act {
                GroupAct::Fold(group, fold) => fold_group(server, client, group, fold),
                GroupAct::Dismiss(group, opened_on) => {
                    dismiss_group(server, client, group, opened_on)
                }
                GroupAct::DismissShown => dismiss_shown(server, client),
            }
        });
    }

    /// The notifications of a source the sidebar shows, each under the id
    /// the Notifications view gives it.
    pub(crate) fn notice_group_shown(&self, group: &str) -> Vec<Item> {
        self.sidebar_notice_items()
            .into_iter()
            .filter(|i| history::group_of_row(i) == group)
            .collect()
    }

    /// A kept notification's menu: its menu as the sidebar's has it, but
    /// one the sidebar no longer shows is neither put away nor offered to
    /// be.
    fn notice_menu_choices(&self, item: &Item) -> Vec<Choice> {
        let list = self.item_choices(&ID, item, &[]);
        if history::shown(item) {
            return list;
        }
        list.into_iter()
            .filter(|c| !choices::puts_away(&c.act))
            .collect()
    }

    /// Whether a kept notification's service is turned off (`github` for
    /// a PR's news, `linear` for the Inbox),
    /// saying so: its choices would reach it.
    fn notice_service_off(&mut self, client: ClientId, item: &Item) -> bool {
        let (source, _) = choices::notice_of(item);
        let (key, name) = match source.as_str() {
            "prs" => (settings::Key::GITHUB, "GitHub"),
            "inbox" => (settings::Key::LINEAR, "Linear"),
            _ => return false,
        };
        if settings::is_on(key) {
            return false;
        }
        self.say(Some(client), &format!("{name} is off in Settings."));
        true
    }

    /// A kept notification's whole menu, which Enter opens.
    fn notice_entry_menu(&mut self, client: ClientId, item: Item) {
        if self.notice_service_off(client, &item) {
            return;
        }
        let list = self.notice_menu_choices(&item);
        if list.is_empty() {
            return;
        }
        let body = choices::item_body(&ID, &item);
        let seen = choices::is_slack_message(&ID, &item);
        let notice = kept_notice(&item);
        let title = menu_title(&item);
        self.mission_menu(
            client,
            title,
            body,
            list,
            seen.then_some(item),
            notice,
            false,
            0,
        );
    }
}

/// The Notifications view as a history by day (`history`):
/// a keycap for each kind with its week's count, the one shown lit, and
/// the week's count and the sidebar's at the right; the column heads over
/// a dashed rule; then each day's label and its notifications, a row each:
/// its time, its kind's mark, its title (bright while the sidebar shows
/// it), what it led to, and whether the sidebar still shows it.
///
/// By where they come from (`notices_grouped`, board 115) the headings take
/// the keycaps' and the days' place: each source's, ▾ open or ▸ folded with
/// its count, which the cursor rests on; a sub-heading dim under it where it
/// is split; and each row's time with its day once it isn't today's.
#[allow(clippy::too_many_arguments)]
pub(crate) fn history_board(
    view: &View,
    counts: &history::Counts,
    cols: usize,
    rows: usize,
    m: &Mission,
    top_row: usize,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) {
    use crate::sidebar::history::Kind;
    let theme = &m.snap.theme;
    let caps = m.snap.caps;
    let grouped = m.snap.notices_grouped;
    // A chip for each kind, which a click shows alone (as `m`'s menu does).
    let mut spans = vec![Span::raw(" ")];
    let mut x = 1;
    for key in (1..=7).filter(|_| !grouped) {
        let name = Kind::of_key(key).map_or("All", Kind::name);
        let lit = m.notice_kind == key;
        let under = m.hover == Some(Spot::Kind(key)) || m.focus == Some(Focus::Kind(key));
        let tone = if lit { Tone::Accent } else { Tone::Dim };
        let mut cap = kit::chip(
            &format!("{name} {}", counts.keys[key - 1]),
            tone,
            caps,
            theme,
        );
        cap.push(Span::raw(" "));
        if under && !lit {
            cap = cap
                .into_iter()
                .map(|s| {
                    let style = s.style.bg(kit::Surface::Raised.color(theme));
                    Span::styled(s.content, style)
                })
                .collect();
        }
        let w = text::spans_width(&cap);
        hits.push(HitBox {
            y: (top_row + lines.len()) as u16,
            x0: x as u16,
            x1: (x + w).saturating_sub(1) as u16,
            spot: Spot::Kind(key),
        });
        x += w;
        spans.extend(cap);
    }
    let total = format!(
        "{} this week · {} in the sidebar ",
        counts.week, counts.shown
    );
    let gap = cols.saturating_sub(x + width(&total));
    if gap > 0 {
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(total, Tone::Dim.style(theme)));
    }
    lines.push(Line {
        spans: kit::fit(spans, cols, Style::new()),
        fill: None,
    });
    if !grouped {
        lines.push(Row::default().line(cols, None));
    }
    // The rows a column narrower while the scroll bar is beside them: the
    // heads and their rule take the two lines before them.
    let items = &view.data.items;
    let room = rows.saturating_sub(1 + lines.len() + 2).max(1);
    let full = cols;
    let cols = if m.snap.rules.scroll_bars && items.len() > room && cols > 1 {
        cols - 1
    } else {
        cols
    };
    // The column heads.
    // Wider where a row's time names its day too ("Nov 13 12:05 PM").
    // In a narrow cell (several views at once) the clock time alone, so
    // the title keeps its room.
    let dated = grouped && cols >= DATED_FROM;
    let when: usize = if dated {
        crate::ui::when::SHORT_WIDTH + 1
    } else {
        9
    };
    const SIDEBAR: usize = 10;
    let rest = cols.saturating_sub(1 + when + 3 + SIDEBAR);
    let led_w = (rest * 2 / 5).min(36);
    let what_w = rest.saturating_sub(led_w + 2);
    let head = |text: &str| Span::styled(text.to_uppercase(), Tone::Dim.bold(theme));
    let pad = |n: usize| Span::raw(" ".repeat(n));
    lines.push(Line {
        spans: kit::fit(
            vec![
                pad(2),
                head(&format!("{:>w$}", "When", w = when - 2)),
                pad(3),
                head(&text::pad("What", what_w)),
                pad(2),
                head(&text::pad("What it led to", led_w)),
                pad(1),
                head(&format!("{:>w$}", "Sidebar", w = SIDEBAR - 1)),
            ],
            cols,
            Style::new(),
        ),
        fill: None,
    });
    lines.push(Line {
        spans: vec![
            Span::raw(" "),
            kit::head_rule(cols.saturating_sub(2), theme),
            Span::raw(" "),
        ],
        fill: None,
    });
    if items.is_empty() {
        let empty = view.data.empty.clone().unwrap_or_default();
        lines.push(
            Row::default()
                .put(format!("  {empty}"), fg(theme.dim))
                .take()
                .line(cols, None),
        );
        return;
    }
    let cursor = m.cursor.max(0) as usize;
    let first = (cursor + 1).saturating_sub(room);
    let rows_from = lines.len();
    for (index, item) in items.iter().enumerate().skip(first).take(room) {
        let chosen = index == cursor && m.cursor >= 0;
        let lit = !chosen && m.hover == Some(Spot::Index(index as isize));
        hits.push(HitBox {
            y: (top_row + lines.len()) as u16,
            x0: 0,
            x1: cols.saturating_sub(1) as u16,
            spot: Spot::Index(index as isize),
        });
        let count_of = |item: &Item| {
            item.data
                .get("count")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0)
        };
        let spans: Vec<Span<'static>> = if let Some(name) = history::group_heading(item) {
            let folded = history::folded(item);
            let mut spans = vec![
                Span::styled(if folded { " ▸ " } else { " ▾ " }, Tone::Dim.style(theme)),
                Span::styled(
                    name.to_uppercase(),
                    if chosen {
                        Tone::Text.bold(theme)
                    } else {
                        Tone::Dim.bold(theme)
                    },
                ),
                // Under a filter its rows are the matches, not its count.
                Span::styled(
                    if history::under_filter(item) {
                        String::new()
                    } else {
                        format!(" {}", count_of(item))
                    },
                    Tone::Dim.style(theme),
                ),
            ];
            if folded {
                spans.push(Span::styled("   folded", Tone::Faint.style(theme)));
            }
            spans
        } else if history::is_part(item) {
            vec![
                Span::styled(format!("   {}", item.title), Tone::Dim.style(theme)),
                Span::styled(format!("  {}", count_of(item)), Tone::Faint.style(theme)),
            ]
        } else if views::is_header(item) {
            let count = count_of(item) as usize;
            kit::label(
                &item.title,
                Tone::Dim,
                Some(count),
                cols.saturating_sub(1),
                theme,
            )
        } else if history::fold_of(item).is_some() {
            vec![
                Span::styled(
                    format!(" ▸ {}", item.title.to_uppercase()),
                    Tone::Dim.bold(theme),
                ),
                Span::styled(format!("   {}", item.detail), Tone::Faint.style(theme)),
            ]
        } else {
            let (sidebar, led_to) = history::notice_of(item).unwrap_or_default();
            let shown = sidebar == crate::sidebar::history::Sidebar::Shown.word();
            let now = jiff::Timestamp::from_second(m.snap.now_secs)
                .unwrap_or_default()
                .to_zoned(m.snap.tz.clone());
            // Its day and time by source, its day alone in a narrow cell,
            // the clock time alone under its day's heading; a meeting to
            // come's start too, so it fits the column.
            let at = item
                .time
                .map(|t| {
                    if dated {
                        crate::ui::when::short(t, &now)
                    } else if grouped {
                        crate::ui::when::compact(t, &now)
                    } else {
                        crate::ui::when::clock(t, &now)
                    }
                })
                .unwrap_or_default();
            let (source, _) = super::choices::notice_of(item);
            let mark = match crate::sidebar::history::kind_of(&source) {
                _ if item.state == State::Attention => Mark::Failed,
                Some(Kind::Landed) => Mark::Landing,
                Some(Kind::Prs) => Mark::Passed,
                Some(Kind::Slack) => Mark::Mention,
                Some(Kind::Inbox) => Mark::Comment,
                Some(Kind::Calendar) => Mark::Reminder,
                Some(Kind::Notes) => Mark::Note,
                None => Mark::Idle,
            };
            let title = if shown {
                Tone::Text.style(theme).fg(theme.bright)
            } else {
                Tone::Dim.style(theme)
            };
            let state = if shown { Tone::Accent } else { Tone::Faint };
            vec![
                Span::styled(format!("{at:>w$} ", w = when - 1), Tone::Faint.style(theme)),
                kit::mark(mark, m.snap.frame, theme),
                Span::raw(" "),
                Span::styled(text::pad(&text::cut(&item.title, what_w), what_w), title),
                pad(2),
                Span::styled(
                    text::pad(&text::cut(led_to, led_w), led_w),
                    Tone::Dim.style(theme),
                ),
                pad(1),
                Span::styled(
                    format!("{sidebar:>w$}", w = SIDEBAR - 1),
                    state.style(theme),
                ),
            ]
        };
        let mut line = kit::row(spans, cols, chosen, theme);
        if lit {
            line = line
                .into_iter()
                .map(|s| {
                    let style = s.style.bg(theme.panel);
                    Span::styled(s.content, style)
                })
                .collect();
        }
        lines.push(Line {
            spans: line,
            fill: None,
        });
    }
    rows_bar(&mut lines[rows_from..], (items.len(), first, room), full, m);
}

/// The narrowest the grouped notifications say a row's day with its time.
const DATED_FROM: usize = 72;

/// When a notification came, for its row's end: the clock time alone
/// under a day's heading (the history), with its day under a source's
/// heading (`history::grouped`), else the date and the time; a
/// meeting still to come says when it starts.
fn notice_when(item: &Item, now: &jiff::Zoned, dated: bool) -> String {
    let Some(ms) = item.time else {
        return String::new();
    };
    let to_come = ms.div_euclid(1000) > now.timestamp().as_second();
    // A kept row, or a live one under a source's heading.
    if (super::history::notice_of(item).is_some() || item.group.is_some()) && !to_come {
        // Under its source's heading, which names no day, its day too:
        // with its time where the list has room, else alone.
        if item.group.is_some() && dated {
            crate::ui::when::short(ms, now)
        } else if item.group.is_some() {
            crate::ui::when::compact(ms, now)
        } else {
            crate::ui::when::clock(ms, now)
        }
    } else {
        crate::ui::when::notice(ms, now)
    }
}
