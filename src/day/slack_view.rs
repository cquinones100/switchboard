//! The Slack view as mission control asks for it (`MissionView`): what
//! the Slack part last saved, a message's or a reminder's menu (board
//! 107), the board's own moves between its sections, messages and thread,
//! the thread, pictures, photos and emoji drawn beside its messages, what
//! a client has seen of it, the reply box (board 108), and a picture or
//! video played from a message. The board itself is drawn by
//! `mission::slack_board`.

use crate::items::{Item, Target, ViewData};
use crate::mission::MissionState;
use crate::mission::choices::{Choice, Ctx, Do, add_hand_offs, choice, handoff, text, whole};
use crate::mission::mission_view::{Asking, Canvas, Hints, Kept, MissionView};
use crate::mission::slack_board;
use crate::mission::view_acts::{Facts, Whole};
use crate::mission::views::{Group, View, ViewId};
use crate::mission::{After, Focus, Mission, MissionEvent, Pane, Spot};
use crate::mux::input::{Key, KeyCode};
use crate::mux::part::CtxExt as _;
use crate::mux::server::{ClientId, Event, Server};
use crate::settings;
use crate::ui::kit::Tone;
use crate::ui::kit::nav::{self, Move};
use crate::ui::{Confirm, Menu, MenuOption, Outcome};

/// What is new for you on Slack.
pub const ID: ViewId = ViewId::new("slack");

pub struct SlackView;

impl MissionView for SlackView {
    /// Its sections in a column of their own, but while the thread is in
    /// the list's place, the sections hidden with it.
    fn has_panel(&self, v: &View, m: &Mission) -> bool {
        let cols = m.laid().0 as usize;
        board_shown(v)
            && slack_board::column(cols)
            && !v.data.items.is_empty()
            && !(m.alone.contains(&ID)
                && settings::is_on(settings::Key::SLACK_THREADS)
                && !slack_board::beside(cols))
    }

    /// Every message shown dismissed or marked read, and Slack looked at
    /// again.
    fn whole_acts(&self, _items: &[Item], shown: &[Item], f: &Facts) -> Vec<(String, Whole)> {
        let mut out = Vec::new();
        let messages = messages_of(shown);
        if !messages.is_empty() {
            out.push((
                "Dismiss every message shown".to_string(),
                Whole::Do(Do::SlackDismiss(messages.clone())),
            ));
            let newest = newest_by_channel(&messages);
            if f.slack_mark_read && !newest.is_empty() {
                out.push((
                    "Mark every message shown read in Slack".to_string(),
                    Whole::SlackMarkRead(newest),
                ));
            }
        }
        if f.slack_background {
            out.push((
                "Check Slack again".to_string(),
                Whole::CheckSlack { down: f.slack_down },
            ));
        }
        out
    }

    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Slack"
    }

    fn about(&self) -> &'static str {
        "what is new for you on Slack"
    }

    fn detail(&self) -> &'static str {
        "From the last day: direct messages and mentions first, then replies in your threads and the channels in slack-updates.json; with your own Slack sign-in (switchboard setup slack-user), your reminders that are due too. Enter opens one in Slack or a tab for its thread, or marks a reminder complete. Settings' \"Slack\" (view_slack)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "slack"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Day, 2)
    }

    fn data(&self, s: &mut Server, _asking: &Asking<'_>) -> Option<ViewData> {
        settings::is_on(settings::Key::VIEW_SLACK).then(|| s.part::<super::Day>().slack.clone())
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        (count(view), Tone::Accent)
    }

    fn held(&self, view: &View) -> Option<usize> {
        Some(count(view))
    }

    /// What it shows in full, for what leaving the board marks seen, kept
    /// while the view is turned off; and with it in front, what its From
    /// your work reads: today's Calendar and the Tickets as they are,
    /// whatever day the Calendar shows or the filter leaves.
    fn gathered(&self, m: &mut Mission, all: &[View]) {
        if let Some(v) = all.iter().find(|v| v.id == ID) {
            m.slack_all = v.data.items.iter().map(|i| i.id.clone()).collect();
        }
        m.snap.slack_work = if m.current().is_some_and(|v| v.id == ID) {
            all.iter()
                .filter(|v| {
                    v.id == crate::day::calendar_view::ID
                        || v.id == crate::mission::board_view::TICKETS
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
    }

    /// Its messages by section, so each section's are together, oldest to
    /// newest.
    fn order(&self, _m: &Mission, items: &mut Vec<Item>) {
        slack_board::in_order(items, settings::is_on(settings::Key::SLACK_THREADS));
    }

    /// Its conversations move up as new messages come, and it shows only
    /// the chosen one's section.
    fn follows_chosen(&self, _m: &Mission) -> bool {
        true
    }

    /// The chosen row's section, and whether it was that section's newest.
    fn before_prepare(&self, m: &Mission) -> Kept {
        let v = m.current().filter(|v| v.id == ID)?;
        let items = &v.data.items;
        let before = slack_board::section_key_at(items, m.cursor)
            .map(|key| (key, slack_board::on_newest(items, m.cursor)));
        Some(Box::new(before))
    }

    /// It opens its section at the newest row, as Slack opens a
    /// conversation: brought to the front, or opened by name while in
    /// front. A cursor on a section's newest row follows a new message
    /// landing below it, and one whose row went (dismissed) stays in its
    /// section, on its newest, or, with the section gone, goes to the newest
    /// of the one now in its place. Rows arriving where there were none
    /// open it too.
    fn after_prepare(&self, m: &mut Mission, kept: Kept, chosen_found: bool) -> bool {
        let before = kept
            .and_then(|k| k.downcast::<Option<Before>>().ok())
            .and_then(|b| *b);
        let to = m.current().and_then(|v| {
            let items = &v.data.items;
            let opened = m.fresh == Some(ID) || !m.slack_was_shown;
            match &before {
                _ if opened => Some(slack_board::section_step(items, m.cursor, 0)),
                None => Some(slack_board::section_step(items, m.cursor, 0)),
                // An older row gone leaves the cursor on the row after it,
                // in the same section.
                Some((key, newest)) if *newest || !chosen_found => {
                    match slack_board::newest_in(items, key) {
                        Some(at) if *newest => Some(at),
                        Some(_) => None,
                        // The last section gone: the one now last.
                        None => Some(slack_board::section_step(
                            items,
                            m.cursor.min(items.len() as isize - 1),
                            0,
                        )),
                    }
                }
                _ => None,
            }
        });
        if let Some(to) = to {
            m.cursor = to;
        }
        false
    }

    /// Its thread, pictures, photos and emoji, whether it is in front or a
    /// cell among views shown at once; and once it shows neither in front
    /// nor beside it, what it showed is seen.
    fn every_prepare(
        &self,
        s: &mut Server,
        _client: ClientId,
        m: &mut Mission,
    ) -> Option<crate::mission::mission_view::Then> {
        s.slack_board_extras(m);
        let now = m.current().is_some_and(|v| v.id == ID) || m.grid_has("slack");
        let left = std::mem::replace(&mut m.slack_was_shown, now) && !now;
        if !left {
            return None;
        }
        let seen = m.slack_seen();
        m.slack_viewed = None;
        Some(Box::new(move |s: &mut Server| {
            s.with(|p: &mut super::Day, ctx| p.slack_left(ctx, seen))
        }))
    }

    /// A picture in the chosen message's thread: shown.
    fn picture_clicked(&self, s: &mut Server, client: ClientId) {
        s.slack_play_now(client, None, None);
    }

    /// The board opens on its first section before the cursor reaches the
    /// item, which never showed it: what it had viewed before stands, and
    /// only the item's section counts as shown.
    fn before_show_in(&self, m: Option<&Mission>) -> Kept {
        Some(Box::new(m.and_then(|m| m.slack_viewed.clone())))
    }

    fn after_show_in(&self, m: &mut Mission, kept: Kept) {
        if let Some(viewed) = kept.and_then(|k| k.downcast().ok()) {
            m.slack_viewed = *viewed;
        }
    }

    /// A message seen puts its notification away.
    fn keeps_shown_in(&self) -> bool {
        true
    }

    /// A message acted on, whatever was picked, is seen.
    fn acted(&self, s: &mut Server, item: &Item) {
        s.with(|p: &mut super::Day, ctx| p.slack_item_acted(ctx, item));
    }

    /// Left while shown, in front or among several views, what it showed
    /// is seen.
    fn closing(&self, m: &Mission) -> Option<crate::mission::mission_view::Then> {
        if !m.current().is_some_and(|v| v.id == ID) && !m.grid_has("slack") {
            return None;
        }
        let seen = m.slack_seen();
        Some(Box::new(move |s: &mut Server| {
            s.with(|p: &mut super::Day, ctx| p.slack_left(ctx, seen))
        }))
    }

    /// A message's thread row stands for each message of the thread.
    fn stands_for(&self, item: &Item, id: &str) -> bool {
        item.id == id || slack_board::members(item).iter().any(|m| m.id == id)
    }

    fn while_shown(&self, s: &mut Server) {
        if settings::is_on(settings::Key::SLACK_BACKGROUND) {
            s.part_mut::<super::Day>().connector_shown("Slack");
        }
    }

    fn came_to(&self, s: &mut Server) {
        s.with(|p: &mut super::Day, ctx| p.slack_opened(ctx));
    }

    /// The chosen message brings its thread.
    fn moves_prepare(&self, v: &View) -> bool {
        board_shown(v)
    }

    fn hints(&self, v: &View, m: &Mission) -> Hints {
        if !board_shown(v) {
            return Hints::default();
        }
        let thread = settings::is_on(settings::Key::SLACK_THREADS)
            && !slack_board::beside(m.laid().0 as usize);
        let moves: &'static [(&'static str, &'static str)] = if m.panes().contains(&Pane::Panel) {
            &[("jk", "move"), ("hl", "sections, messages, thread")]
        } else {
            &[("jk", "move"), ("hl", "section")]
        };
        Hints {
            moves,
            rest: if thread {
                &[("i", "thread"), ("/", "filter")]
            } else {
                &[("/", "filter")]
            },
            ..Hints::default()
        }
    }

    fn panel_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("jk", "section"),
            ("l", "its messages"),
            ("m", "view actions"),
        ]
    }

    fn panel_step(&self, v: &View, cursor: isize, by: isize) -> isize {
        slack_board::section_step(&v.data.items, cursor, by)
    }

    /// Its sections chooses what its list shows.
    fn panel_chooses(&self, _m: &Mission, v: &View) -> bool {
        board_shown(v)
    }

    fn panel_at(&self, m: &Mission, col: u16) -> bool {
        sections_at(m, col)
    }

    /// Esc goes back past a kept filter, as it always has.
    fn filter_before_back(&self) -> bool {
        true
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        if !board_shown(v) {
            crate::mission::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
            return;
        }
        let (cols, rows, lines, hits, meters) = (c.cols, c.rows, c.lines, c.hits, c.meters);
        let snap = &m.snap;
        let theme = &snap.theme;
        let look = slack_board::Look {
            cols,
            rows: rows.saturating_sub(1 + lines.len()),
            top_row: lines.len(),
            cursor: usize::try_from(m.cursor).ok(),
            theme,
            caps: snap.caps,
            now_ms: snap.now_secs * 1000,
            tz: &snap.tz,
            thread: snap.slack_thread.as_ref(),
            threads_on: crate::settings::is_on(settings::Key::SLACK_THREADS),
            pictures: &snap.slack_pictures,
            graphics: snap.cell.is_some(),
            work: &snap.slack_work,
            tabs: if snap.all_tabs.is_empty() {
                &snap.tabs
            } else {
                &snap.all_tabs
            },
            side_top: m.side_top(),
            thread_open: m.alone.contains(&ID),
            failed: snap.slack_thread_failed.as_deref(),
            files_failed: &snap.slack_files_failed,
            files_kept: &snap.slack_files_kept,
            hover: match m.hover {
                Some(Spot::Index(i)) => usize::try_from(i).ok(),
                _ => None,
            },
            hover_section: match m.hover {
                Some(Spot::Choose(i)) => usize::try_from(i).ok(),
                _ => None,
            },
            sections_focused: m.pane_now() == Pane::Panel,
            emoji_on: crate::day::slack_emoji::on(),
            emoji: &snap.slack_emoji,
        };
        let (board, at, images) = slack_board::board(v, &look);
        lines.extend(board);
        hits.extend(at);
        meters.extend(images);
    }

    fn alone_label(
        &self,
        m: &Mission,
        cols: usize,
        _chosen: Option<&Item>,
    ) -> Option<&'static str> {
        let v = m.current()?;
        (board_shown(v)
            && !slack_board::beside(cols)
            && settings::is_on(settings::Key::SLACK_THREADS))
        .then_some("Show the chosen thread")
    }

    /// The one section it shows, what an item's menu is opened among.
    fn shown(&self, m: &Mission, v: &View) -> Vec<Item> {
        if !board_shown(v) {
            return v.data.items.clone();
        }
        shown_rows(m, v)
            .into_iter()
            .map(|i| v.data.items[i].clone())
            .collect()
    }

    /// A message's menu, ending with dismissing every message shown while
    /// the section shows more than one row (board 107).
    fn item_choices_among(&self, item: &Item, shown: &[Item], ctx: &Ctx<'_>) -> Vec<Choice> {
        let mut out = self.item_choices(item, ctx);
        let messages = messages_of(shown);
        if slack_board::is_mine(item) {
            return out;
        }
        if item.data.get("message").is_some() && shown.len() > 1 && !messages.is_empty() {
            out.push(choice(
                'X',
                "Dismiss every message shown",
                Do::SlackDismiss(messages),
            ));
        }
        out
    }

    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        let mut out = Vec::new();
        // One of your reminders: completing it in Slack, asked first,
        // where Slack lists it, then dismissing it here.
        if item.data.get("reminder").is_some() {
            let id = text(&item.data, "/reminder").to_string();
            out.push(choice(
                'c',
                "Mark it complete",
                Do::SlackReminderDone {
                    id,
                    text: whole(item),
                },
            ));
            if let Target::Url(url) = &item.target {
                out.push(choice('o', "Open it in Slack", Do::Open(url.clone())));
            }
            out.push(choice(
                'x',
                "Dismiss it",
                Do::SlackDismiss(vec![item.clone()]),
            ));
            return out;
        }
        // Opening it, replying (board 107), a tab for its thread, sending
        // it to a tab, its link, then dismissing.
        if let Target::Url(url) = &item.target {
            out.push(choice('o', "Open it in Slack", Do::Open(url.clone())));
        }
        // One you wrote asks nothing of you.
        if slack_board::is_mine(item) {
            return out;
        }
        if ctx.slack_reply {
            for (reply, key) in crate::day::slack_reply::replies_of(item)
                .into_iter()
                .zip(['r', 'R'])
            {
                out.push(choice(key, reply.label(), Do::SlackReply(Box::new(reply))));
            }
        }
        if let Target::Url(url) = &item.target {
            let thread = handoff("slack", item);
            if let Some(h) = thread.clone() {
                out.push(choice('t', "Open a tab for it", Do::TabFor(Box::new(h))));
            }
            add_hand_offs(&mut out, thread, ctx);
            out.push(choice('y', "Copy its link", Do::Copy(url.clone())));
        }
        if item.data.get("message").is_some() {
            out.push(choice(
                'x',
                "Dismiss it, until its thread gets a reply",
                Do::SlackDismiss(slack_board::members(item)),
            ));
        }
        out
    }

    /// A message's whole text.
    fn body(&self, item: &Item) -> Option<String> {
        Some(whole(item))
    }

    /// Opened, it is read in Slack too, while that is on.
    fn item_opened(&self, s: &mut Server, item: &Item) {
        s.with(|p: &mut super::Day, ctx| p.slack_item_opened(ctx, item));
    }

    /// A message or a reminder acted on, whatever was picked, is seen.
    fn marks_seen(&self, item: &Item) -> bool {
        is_message(item)
    }

    /// A message with a picture or video in its thread plays it, after
    /// opening it.
    fn menu_more(&self, s: &Server, item: &Item, list: &mut Vec<Choice>) {
        let playable = settings::is_on(settings::Key::SLACK_THREADS)
            && !slack_board::is_mine(item)
            && !s
                .part::<super::Day>()
                .slack_playable(item, None)
                .0
                .is_empty();
        if playable {
            // Second, but never between the two dismissing choices that end
            // a message's menu in a section of several rows.
            let mut at = 1.min(list.len());
            let dismisses = |c: &Choice| matches!(c.act, Do::SlackDismiss(_));
            if at < list.len() && dismisses(&list[at - 1]) && dismisses(&list[at]) {
                at -= 1;
            }
            list.insert(
                at,
                Choice {
                    key: 'p',
                    label: "Play its video or show its picture".into(),
                    act: Do::SlackPlay(Box::new(item.clone())),
                },
            );
        }
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }

    fn key(&self, _s: &mut Server, _client: ClientId, m: &mut Mission, k: Key) -> bool {
        board_key(m, k)
    }
}

/// The chosen row's section before the view is put together again, and
/// whether it was that section's newest.
type Before = ((slack_board::Kind, String), bool);

/// Whether the view is drawn as its board: once something is saved.
pub fn board_shown(v: &View) -> bool {
    v.id == ID && v.loaded && v.data.at.is_some()
}

/// Whether an item of the Slack view is a message or a reminder, which an
/// item's menu marks seen whatever is picked in it.
pub fn is_message(item: &Item) -> bool {
    item.data.get("message").is_some() || item.data.get("reminder").is_some()
}

/// The Slack board's own keys: `h` and `l` move the focus between the
/// sections, the messages and the thread, as `C-w` and a direction do
/// (with the sections folded into a line, they change the section);
/// `j` and `k` in the messages stay within the section; `i` (or Esc)
/// shows or hides the thread in the list's place on a screen too
/// narrow for both. Enter opens the message's menu, as in every view,
/// which plays its video or shows its picture. True when it took the
/// key.
fn board_key(m: &mut Mission, k: Key) -> bool {
    let shown = m.current().is_some_and(board_shown);
    let step = nav::step(k);
    if !shown || !(k.mods.is_empty() || k.code == KeyCode::Enter || step.is_some()) {
        return false;
    }
    // With the sections folded into a line, or no panes to move
    // between, h and l change the
    // section.
    let folded = !slack_board::column(m.laid().0 as usize) || !m.panes().contains(&Pane::Panel);
    if let Some(by) = step.and_then(Move::cols) {
        if folded {
            if let Some(v) = m.current() {
                m.cursor = slack_board::section_step(&v.data.items, m.cursor, by);
            }
        } else {
            let panes = m.panes();
            let at = panes.iter().position(|p| *p == m.pane_now()).unwrap_or(0);
            if let Some(to) = at.checked_add_signed(by).and_then(|i| panes.get(i)) {
                m.pane = Some((m.view, *to));
            }
        }
        if m.focus.is_some() {
            m.focus = Some(Focus::Item);
        }
        return true;
    }
    if let Some(by) = step.and_then(Move::rows)
        && m.pane_now() == Pane::List
    {
        if let Some(v) = m.current() {
            m.cursor = slack_board::row_step(&v.data.items, m.cursor, by);
        }
        if m.focus.is_some() {
            m.focus = Some(Focus::Item);
        }
        return true;
    }
    false
}

/// How many rows the view holds, leaving out those of your own messages.
fn count(view: &View) -> usize {
    let theirs = |i: &&Item| !slack_board::is_mine(i);
    view.data.items.iter().filter(theirs).count()
}

/// Every message the rows `shown` stand for, each thread's members
/// included: what the `m` menu's and a message's menu's "Dismiss every
/// message shown" dismiss.
fn messages_of(shown: &[Item]) -> Vec<Item> {
    shown
        .iter()
        .filter(|i| i.data.get("message").is_some())
        .flat_map(slack_board::members)
        .collect()
}

/// The Slack board's messages on screen, by their places in `view`: the
/// chosen section's, or with the thread in the list's place on a narrow
/// screen, the chosen message alone.
pub fn shown_rows(m: &Mission, view: &View) -> Vec<usize> {
    let thread_alone = m.alone.contains(&ID)
        && settings::is_on(settings::Key::SLACK_THREADS)
        && !slack_board::beside(m.laid().0 as usize);
    if thread_alone {
        usize::try_from(m.cursor)
            .ok()
            .filter(|c| *c < view.data.items.len())
            .into_iter()
            .collect()
    } else {
        slack_board::shown(&view.data.items, m.cursor)
    }
}

/// Whether column `col` is the Slack board's sections column, its own
/// pane, in the view in front, where its sections were last drawn (a cell
/// of views shown at once starts where it is).
pub fn sections_at(m: &Mission, col: u16) -> bool {
    let shown = m.current().is_some_and(board_shown);
    shown
        && m.hits.iter().any(|h| {
            matches!(h.spot, Spot::Choose(_))
                && usize::from(h.x1 - h.x0) + 1 == slack_board::SECTIONS_W
                && (h.x0..=h.x1).contains(&col)
        })
}

impl Server {
    /// What the Slack board in front draws beyond its items: the chosen
    /// message's thread and its pictures (`Day::slack_extras`), and the
    /// photos of the people it shows.
    fn slack_board_extras(&mut self, m: &mut Mission) {
        // A Slack cell without the focus, among views shown at once, shows
        // its first section, which has been shown too.
        let cell = m
            .grid_shown()
            .into_iter()
            .filter(|(_, at)| *at != m.view)
            .filter_map(|(_, at)| at.checked_sub(1).and_then(|i| m.snap.views.get(i)))
            .find(|v| board_shown(v))
            .cloned();
        // The workspace's own emoji in what the boards show: a cell's first
        // section, then the board in front's rows and thread.
        let mut emoji_names: Vec<String> = Vec::new();
        if let Some(v) = cell {
            let first = slack_board::shown(&v.data.items, -1);
            emoji_names.extend(
                first
                    .iter()
                    .flat_map(|i| slack_board::words_of(&v.data.items[*i]))
                    .flat_map(|text| {
                        crate::day::slack_emoji::custom_names(&text).collect::<Vec<_>>()
                    }),
            );
            m.slack_viewed.get_or_insert_default().extend(
                first
                    .into_iter()
                    .flat_map(|i| slack_board::members(&v.data.items[i]))
                    .map(|item| (item.id.clone(), item)),
            );
        }
        let Some(view) = m.current().filter(|v| board_shown(v)).cloned() else {
            // The board isn't in front, so it shows no thread: a Slack
            // cell without the focus, among views shown at once, has no
            // message chosen.
            self.part_mut::<crate::day::Day>().slack_pane_shows(None);
            m.alone.remove(&ID);
            // Nor its pictures, so no GIF of it steps on.
            m.snap.slack_pictures.clear();
            m.snap.slack_emoji = self.with(|e: &mut crate::day::slack_emoji::SlackEmojis, ctx| {
                e.slack_emoji(ctx, emoji_names)
            });
            return;
        };
        // What the board shows has been shown, every message of a thread's
        // row.
        let shown = shown_rows(m, &view);
        m.slack_viewed.get_or_insert_default().extend(
            shown
                .into_iter()
                .flat_map(|i| slack_board::members(&view.data.items[i]))
                .map(|item| (item.id.clone(), item)),
        );
        // Its thread beside the list, or in its place: opened once it has
        // shown a moment.
        let pane_shown = settings::is_on(settings::Key::SLACK_THREADS)
            && (slack_board::beside(m.laid().0 as usize) || m.alone.contains(&ID));
        self.part_mut::<crate::day::Day>()
            .slack_pane_shows(m.chosen_item().filter(|_| pane_shown));
        let extras =
            self.with(|p: &mut crate::day::Day, ctx| p.slack_extras(ctx, m.chosen_item(), true));
        let (thread, pictures) = (extras.thread, extras.pictures);
        m.snap.slack_thread_failed = extras.failed;
        m.snap.slack_files_failed = extras.unread;
        m.snap.slack_files_kept = extras.kept;
        for who in slack_board::people(&view, thread.as_ref()) {
            if let Some(photo) = self.with(|p: &mut crate::photos::Photos, ctx| p.photo(ctx, &who))
            {
                m.snap.photos.insert(who, photo);
            }
        }
        emoji_names.extend(
            shown_rows(m, &view)
                .into_iter()
                .flat_map(|i| {
                    let item = &view.data.items[i];
                    // A reaction's emoji, which the row names, too.
                    let reaction = item
                        .data
                        .pointer("/reaction/name")
                        .and_then(serde_json::Value::as_str)
                        .map(|name| format!(":{name}:"));
                    slack_board::words_of(item).into_iter().chain(reaction)
                })
                .chain(thread.iter().flat_map(|t| {
                    t.messages.iter().flat_map(|s| {
                        std::iter::once(s.text.clone())
                            .chain(s.reactions.iter().map(|r| format!(":{}:", r.name)))
                    })
                }))
                .flat_map(|text| crate::day::slack_emoji::custom_names(&text).collect::<Vec<_>>()),
        );
        m.snap.slack_emoji = self.with(|e: &mut crate::day::slack_emoji::SlackEmojis, ctx| {
            e.slack_emoji(ctx, emoji_names)
        });
        // With no pane beside the list, only the chosen message's own
        // pictures are drawn, on its row, and with no graphics none, so only
        // those drawn are held to step.
        let mut pictures = pictures;
        if m.snap.cell.is_none() {
            pictures.clear();
        } else if !pane_shown {
            let ts = m
                .chosen_item()
                .and_then(|i| i.data.get("ts"))
                .and_then(serde_json::Value::as_str);
            let own: std::collections::HashSet<&str> = thread
                .iter()
                .flat_map(|t| t.messages.iter())
                .filter(|said| Some(said.ts.as_str()) == ts)
                .flat_map(|said| said.files.iter().map(|f| f.id.as_str()))
                .collect();
            pictures.retain(|id, _| own.contains(id.as_str()));
        }
        m.snap.slack_thread = thread;
        m.snap.slack_pictures = pictures;
    }

    /// The chosen Slack message's video played or picture shown with Quick
    /// Look: the one clicked in its thread (`picture_clicked`), else, picked
    /// again from its menu, the thread's next after the one shown last, so
    /// each is reached from the keyboard too. Threads and pictures turned
    /// off in Settings show nothing.
    fn slack_play(&mut self, client: ClientId, m: &mut Mission, item: Option<Item>) {
        let clicked = m.picture_clicked.take();
        if !settings::is_on(settings::Key::SLACK_THREADS) {
            return;
        }
        let Some(item) = item.or_else(|| m.chosen_item().cloned()) else {
            return;
        };
        let (files, clicked) = self
            .part::<crate::day::Day>()
            .slack_playable(&item, clicked);
        if files.is_empty() {
            self.say(
                Some(client),
                "No picture or video of it is on this computer yet: they are read once its thread is.",
            );
            return;
        }
        let at = match (&clicked, &m.slack_shown) {
            (Some(id), _) => files.iter().position(|f| f.0 == *id),
            (None, Some((shown_on, id))) if *shown_on == item.id => files
                .iter()
                .position(|f| f.0 == *id)
                .map(|i| (i + 1) % files.len()),
            _ => None,
        }
        .unwrap_or(0);
        let (id, name, file, video) = files[at].clone();
        m.slack_shown = Some((item.id.clone(), id.clone()));
        // Quick Look alone, never the app its type names: the file is
        // whatever a message's sender uploaded. One it couldn't show is
        // said (`MissionEvent::SlackUnshown`) and logged, since the choice was already
        // told it would show.
        let doing = if video { "Playing" } else { "Showing" };
        let note = if files.len() > 1 {
            format!(
                "{doing} {name} ({} of {}): its menu again for the next.",
                at + 1,
                files.len()
            )
        } else {
            format!("{doing} {name}.")
        };
        // The name is its sender's: in the failure and the log without
        // control characters and cut short, so it stays on its line and a
        // box wraps it.
        let shown: String = name.chars().filter(|c| !c.is_control()).collect();
        let shown = crate::ui::draw::cut(&shown, 60);
        let (tx, row, over) = (self.answers(client), item.id.clone(), note.clone());
        self.part_mut::<MissionState>().slack_launches += 1;
        let launch = self.part::<MissionState>().slack_launches;
        m.slack_launch = launch;
        tokio::task::spawn_blocking(move || {
            if let Err(why) = crate::mux::native::preview::show(&file, tx.queue()) {
                eprintln!(
                    "switchboard server: Slack file {id} chosen from {row}: showing {shown}: {why:#}"
                );
                tx.send(Event::to::<MissionState>(MissionEvent::SlackUnshown {
                    client,
                    launch,
                    over,
                    text: format!("Couldn't show {shown}: {why:#}"),
                }));
            }
        });
        m.note = Some(note);
    }

    /// Runs `slack_play` once mission control is back in its overlay (a
    /// pick from a message's menu, `item`, or a click on a picture of the
    /// chosen one); from the Notifications window, with no mission control,
    /// on a mission of its own, what it did said in a box. `clicked` is
    /// the one of its thread's files to show, by its place among them, else
    /// the next of them.
    pub(crate) fn slack_play_now(
        &mut self,
        client: ClientId,
        item: Option<Item>,
        clicked: Option<usize>,
    ) {
        let (mut m, open) = match self.take_mission(client) {
            Some(m) => (m, true),
            None => {
                let mut m = Mission::new();
                m.slack_shown = self
                    .part_mut::<MissionState>()
                    .slack_shown
                    .get(&client)
                    .cloned();
                (m, false)
            }
        };
        if clicked.is_some() {
            m.picture_clicked = clicked;
        }
        self.slack_play(client, &mut m, item);
        if open {
            self.put_mission(client, m);
            self.mission_redraw();
        } else {
            if let Some(shown) = m.slack_shown {
                self.part_mut::<MissionState>()
                    .slack_shown
                    .insert(client, shown);
            }
            if let Some(note) = m.note {
                self.say(Some(client), &note);
            }
        }
    }

    /// The Slack view's reply box (board 108), `text` typed to start with.
    /// With your own Slack sign-in stored, Send asks first, naming who can
    /// read it, and a yes sends it as you through that token (else, when
    /// it can't be used, as below). Without one, Send leaves the text, as
    /// typed, as Settings' `slack_send_as` says,
    /// for the conversation and thread the item named: as a draft in Slack
    /// (board 109), with nothing asked since nothing is sent, or at once,
    /// which asks first, naming who can read it, a no coming back to the
    /// box with the text kept, and only a yes sending.
    pub(crate) fn slack_reply_box(
        &mut self,
        client: ClientId,
        reply: crate::day::slack_reply::Reply,
        text: &str,
    ) {
        self.slack_reply_box_with(client, reply, text, Vec::new(), None);
    }

    /// `slack_reply_box`, saying in the box why the last Send didn't send.
    pub(crate) fn slack_reply_box_with(
        &mut self,
        client: ClientId,
        reply: crate::day::slack_reply::Reply,
        text: &str,
        mentions: Vec<crate::day::slack_reply::Mention>,
        failed: Option<String>,
    ) {
        use crate::day::slack_reply::Way;
        use crate::mission::reply_box::{MENTIONS_NEED, ReplyBox, mentions_of};
        let state = crate::day::Dirs::here().state;
        let signed_in = || crate::day::slack_reply::sends_as_you(&crate::day::Dirs::here().state);
        let mut boxed = ReplyBox::new(reply.clone(), text)
            .with_mentions(mentions)
            .failed(failed.clone())
            .as_draft(Way::now() == Way::Draft && !signed_in());
        // The people for @, read off the server's task with your own
        // sign-in, or kept from a read within the day.
        match crate::day::slack_user::signed_in(&state).filter(|_| signed_in()) {
            None => boxed.mentions_off(MENTIONS_NEED.to_string()),
            Some(sign_in) => {
                let tx = self.tx.clone();
                let id = boxed.id;
                tokio::spawn(async move {
                    let got = crate::day::slack_reply::people(&state, &sign_in.team).await;
                    let _ = tx.send(Event::Run(Box::new(move |ctx| {
                        if let Some(c) = ctx.client_mut(client)
                            // Either window may hold one.
                            && let Some(b) = c.overlays.every_mut().find_map(|l| {
                                let b = l.overlay.as_mut().as_any_mut().downcast_mut::<ReplyBox>();
                                b.filter(|b| b.id == id)
                            })
                        {
                            match got {
                                Ok(people) => b.set_people(people),
                                Err(why) => b.mentions_off(format!(
                                    "Couldn't read your Slack's people for mentions: {why}"
                                )),
                            }
                            c.dirty = true;
                        }
                    })));
                });
            }
        }
        self.open(
            client,
            Box::new(boxed),
            Some(Box::new(move |server: &mut Server, client, outcome| {
                let Outcome::Picked(p) = outcome else {
                    return;
                };
                let text = p.query;
                let mentions = mentions_of(&p.value);
                // As the setting and the sign-in say now, were either
                // changed under the box.
                let way = Way::now();
                if way == Way::Draft && !signed_in() {
                    server.slack_reply_deliver(client, reply, text, mentions, Way::Draft);
                    return;
                }
                let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                let quoted = format!("\"{}\"", crate::ui::draw::cut(first, 60));
                let question = Confirm::new(reply.question())
                    .list(vec![reply.readers(), quoted])
                    .holding_text();
                server.ask(client, question, move |server, client, yes| {
                    if !yes {
                        // Kept: a reply Slack may have taken still says so.
                        server.slack_reply_box_with(client, reply, &text, mentions, failed);
                        return;
                    }
                    // As the question was asked: a setting changed under it
                    // never turns a send into a draft.
                    server.slack_reply_deliver(client, reply, text, mentions, way);
                });
            })),
        );
    }

    /// Leaves `text` for where `reply` says, through your own token when
    /// one is stored, else as `way` says, through `slack_reply::deliver`,
    /// the one way a message leaves as you. A draft
    /// made: its conversation opened in Slack, the thread for a thread's
    /// reply, so the draft is in front of you, and the box left behind
    /// saying where it is. Sent: said, and what came before it read. Not
    /// delivered: said why, the reply's box back with the text kept.
    fn slack_reply_deliver(
        &mut self,
        client: ClientId,
        reply: crate::day::slack_reply::Reply,
        text: String,
        mentions: Vec<crate::day::slack_reply::Mention>,
        way: crate::day::slack_reply::Way,
    ) {
        use crate::day::slack_reply::{Delivered, Delivery, Way, deliver_with, token_unused};
        let tx = self.answers(client);
        let state = crate::day::Dirs::here().state;
        let signed_in = crate::day::slack_reply::sends_as_you(&state);
        let label = match way {
            Way::Draft if !signed_in => "Making the draft",
            _ => "Sending it",
        };
        self.mission_busy_with(client, label, async move {
            let token = crate::day::slack_reply::token(&state).await;
            let tried = token.is_some();
            let Delivery {
                result,
                token_refused,
            } = deliver_with(&crate::day::ClaudeNow, token, &reply, &text, &mentions, way).await;
            // Through the connector: no token, or one that couldn't be used.
            let connector = !tried || token_refused.is_some();
            let unused = token_refused.as_deref().map(token_unused);
            match result {
                Ok(Delivered::Drafted(link)) => {
                    let opening = match link.clone() {
                        Some(link) => {
                            crate::mission::serve::open_under_busy(
                                tx,
                                client,
                                link,
                                crate::links::Via::Link,
                            )
                            .await
                        }
                        None => None,
                    };
                    let drafted = After::SlackDrafted {
                        reply: Box::new(reply),
                        link,
                        opening,
                        token_refused: unused,
                    };
                    (None, Some(drafted))
                }
                Ok(Delivered::Sent(ts)) => (
                    // On one footer row, the reason first, so its words
                    // are what a narrow footer keeps.
                    Some(match &token_refused {
                        Some(why) => format!("Sent through Claude's connector: {why}"),
                        None => format!("Sent to {}.", reply.place),
                    }),
                    Some(After::SlackReplied {
                        sent: Box::new(reply.sent(
                            &crate::day::slack_look::kept_me(&state),
                            ts.as_deref(),
                            &text,
                        )),
                        shown: reply.shown.clone(),
                        token_refused: unused.map(|u| format!("Sent to {}. {u}", reply.place)),
                    }),
                ),
                Err(none) => {
                    let why = match unused {
                        // What to do first, so a box that cuts its last lines
                        // keeps it.
                        Some(unused) => format!("{}\n{unused}", none.why),
                        None => none.why,
                    };
                    let reply = Box::new(reply);
                    let after = if connector && way == Way::Draft {
                        After::SlackNoDraft {
                            reply,
                            text,
                            mentions,
                            why,
                            draft_there: none.draft_there,
                        }
                    } else {
                        After::SlackReplyAgain {
                            reply,
                            text,
                            mentions,
                            why,
                        }
                    };
                    (None, Some(after))
                }
            }
        });
    }

    /// The box a draft leaves behind: where it is, "OK" chosen, and "Take
    /// me to the draft", which opens it again.
    pub(crate) fn slack_drafted(
        &mut self,
        client: ClientId,
        reply: crate::day::slack_reply::Reply,
        link: Option<String>,
        opening: Option<String>,
        token_refused: Option<String>,
    ) {
        let mut body = reply.drafted();
        if let Some(unused) = token_refused {
            body.push_str(&format!("\n{unused}"));
        }
        if let Some(said) = opening {
            body.push_str(&format!("\n{said}"));
        }
        let mut options = vec![MenuOption::new("OK")];
        if link.is_some() {
            options.push(MenuOption::new("Take me to the draft"));
        }
        let menu = Menu::new("A draft in Slack", options).body(body);
        self.choose(client, menu, move |server, client, chose| {
            if let (Some(1), Some(link)) = (chose, link) {
                server.mission_do(client, Do::Open(link), "Take me to the draft");
            }
        });
    }

    /// The box a draft Slack didn't make leaves: why, and, where a draft
    /// is already there, "Take me to it"; then the reply's box again with
    /// the text kept.
    pub(crate) fn slack_no_draft(
        &mut self,
        client: ClientId,
        reply: crate::day::slack_reply::Reply,
        text: String,
        mentions: Vec<crate::day::slack_reply::Mention>,
        why: String,
        draft_there: bool,
    ) {
        let there = reply.link.clone().filter(|_| draft_there);
        let mut options = vec![MenuOption::new("OK")];
        if there.is_some() {
            options.push(MenuOption::new("Take me to it"));
        }
        let menu = Menu::new("No draft made", options).body(why).holding_text();
        self.choose(client, menu, move |server, client, chose| {
            server.slack_reply_box_with(client, reply, &text, mentions, None);
            if let (Some(1), Some(link)) = (chose, there) {
                server.mission_do(client, Do::Open(link), "Take me to it");
            }
        });
    }
}

/// Each channel's newest message among `messages`, in the order the
/// channels first appear.
pub(crate) fn newest_by_channel(messages: &[Item]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for item in messages {
        let Some(m) = item.data.get("message") else {
            continue;
        };
        let get = |k: &str| {
            m.get(k)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let (channel, ts) = (get("channel"), get("ts"));
        if channel.is_empty() || ts.parse::<f64>().is_err() {
            continue;
        }
        match out.iter_mut().find(|(c, _)| *c == channel) {
            Some((_, kept)) => {
                if ts.parse::<f64>().unwrap_or(0.0) > kept.parse::<f64>().unwrap_or(0.0) {
                    *kept = ts;
                }
            }
            None => out.push((channel, ts)),
        }
    }
    out
}
