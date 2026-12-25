//! The Reminders view (`MissionView`, UX 2.0 board 28): every tab's reminder, which the
//! sidebar lists one by one under Reminders, on a month. Its items are the
//! tabs with a reminder set (`items`), in time order, each its tab's
//! target, so Enter opens the tab's menu as anywhere else.
//!
//! It is drawn as the board draws it (`month`): the month's
//! name, the weekdays across, six weeks each a band headed by a dashed rule
//! with each day's number on it (today's red, the chosen day's lit, days of
//! the months around faint), each reminder an event in its day in its tab's
//! state's tone with the tab's number in its tab color; beside it, the
//! chosen day's reminder with its keys as keycaps (g go there, e change, x
//! clear), then this month's reminders and the later ones, a reminder come
//! due showing a "due" chip in place of its time; under the month, the
//! twelve months ahead as chips counting their reminders. The keys move a
//! chosen day (`Mission::reminders_day`), the month following it. Narrower
//! than `BESIDE_AT`, the pane goes under the month and its lists behind
//! `i`. Drawing reads nothing but
//! the items and the tabs the snapshot holds.

use crate::mission::page::{self, Paged, Stop};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use serde_json::{Value, json};

use super::choices::{Choice, Ctx, MenuFacts, target_choices};
use super::mission_view::{Asking, Canvas, Hints, Kept, MissionView};
use super::serve::TabMenuFrom;
use super::views::{Group, View, ViewId};
use super::{Focus, HitBox, Mission, Spot};
use crate::items::{Item, State, Target, ViewData};
use crate::mux::TabId;
use crate::mux::input::{Key, KeyCode, Mods};
use crate::mux::server::{ClientId, Server};
use crate::sidebar::model::{self, Rules, TabModel};
use crate::sidebar::render::Line;
use crate::sidebar::text::{self, cut, width};
use crate::ui::kit::nav::{self, Move};
use crate::ui::kit::{self, Col, Mark, Tone};
use crate::ui::{PickItem, Picker};

use super::remind;

/// Every tab's reminder, by when it comes due.
pub const ID: ViewId = ViewId::new("reminders");

/// Its `m` menu's options: a reminder on the chosen day, and today.
const REMIND_ON: &str = "remind-on";
const TODAY: &str = "today";

pub struct RemindersView;

impl MissionView for RemindersView {
    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Reminders"
    }

    fn about(&self) -> &'static str {
        "every tab's reminder, by when it comes due"
    }

    fn detail(&self) -> &'static str {
        "Each tab M-p's \"Remind me about this tab later\" set, with the time left, on a month. Enter goes to the tab. Settings' \"Reminders\" (reminders)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "remind", "tabs"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Day, 1)
    }

    fn data(&self, s: &mut Server, _asking: &Asking<'_>) -> Option<ViewData> {
        crate::settings::is_on(crate::settings::Key::REMINDERS).then(|| ViewData {
            items: items(&s.sidebar_all_tabs(), &Rules::now()),
            empty: Some(EMPTY.into()),
            at: Some(1),
            ..ViewData::default()
        })
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        (view.data.items.len(), Tone::Needs)
    }

    /// How many, and how many came due.
    fn header_words(&self, view: &View, _m: &Mission) -> Option<String> {
        Some(bar_words(view))
    }

    fn hints(&self, _v: &View, _m: &Mission) -> Hints {
        Hints {
            moves: &[("hjkl", "day, week"), ("H L", "month")],
            rest: &[],
            ..Hints::default()
        }
    }

    /// The month's reminders, each a stop.
    fn side_by_side(&self, _v: &View, _m: &Mission) -> bool {
        true
    }

    /// By their time.
    fn follows_chosen(&self, _m: &Mission) -> bool {
        true
    }

    /// Whether the chosen day's reminder is the chosen row, which then
    /// takes the chosen day with it once it moves to another.
    fn before_prepare(&self, m: &Mission) -> Kept {
        let chosen = m
            .current()
            .and_then(|v| chosen(m, v))
            .is_some_and(|i| i as isize == m.cursor);
        Some(Box::new(chosen))
    }

    fn after_prepare(&self, _m: &mut Mission, kept: Kept, _chosen_found: bool) -> bool {
        kept.and_then(|k| k.downcast::<bool>().ok())
            .is_some_and(|chosen| *chosen)
    }

    /// A reminder chosen by a click, Tab or a move takes the chosen day to
    /// its own, so what acts on the chosen day's reminder acts on it.
    fn chosen_moved(&self, m: &mut Mission) {
        if let Some(day) = m.chosen_item().map(|i| day_of(i, &m.snap.tz)) {
            m.reminders_day = (day != today(m)).then_some(day);
        }
    }

    /// A day of the month clicked: chosen.
    fn clicked(&self, m: &mut Mission, spot: Spot) -> Option<bool> {
        let Spot::Day(day) = spot else {
            return None;
        };
        choose_day(m, day);
        Some(false)
    }

    /// The month chooses within its chosen day alone.
    fn has_chosen(&self, m: &Mission, v: &View) -> bool {
        chosen(m, v).is_some()
    }

    /// Its keys move its day and act on its reminders.
    fn moves_prepare(&self, _v: &View) -> bool {
        true
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        month(v, m, c.cols, c.rows, c.lines, c.hits);
    }

    fn back_label(&self) -> &'static str {
        "Back to the chosen day"
    }

    fn alone_label(
        &self,
        _m: &Mission,
        cols: usize,
        _chosen: Option<&Item>,
    ) -> Option<&'static str> {
        (cols < BESIDE_AT).then_some("Show this month and later")
    }

    /// A reminder's menu is its tab's, as its card's is.
    fn enter(&self, s: &mut Server, client: ClientId, _m: &Mission, item: &Item) -> bool {
        let Target::Tab(id) = item.target else {
            return false;
        };
        let Some(tab) = s.sidebar_all_tabs().into_iter().find(|t| t.id == id) else {
            return false;
        };
        s.tab_menu(client, &tab, None, TabMenuFrom::Mission);
        true
    }

    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        target_choices(item, ctx)
    }

    /// Its tab's, as Enter opens it.
    fn menu_in_the_app(
        &self,
        s: &Server,
        facts: &MenuFacts,
        item: &Item,
        list: Vec<Choice>,
    ) -> Vec<Choice> {
        let mut tabs = facts.tabs.iter();
        let tab = tabs.find(|t| item.target == Target::Tab(t.id));
        tab.map_or(list, |tab| s.tab_choices_now(tab, &facts.tabs))
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }

    fn view_acts(&self, _s: &Server, m: &Mission) -> Vec<(String, &'static str)> {
        let day = chosen_day(m);
        vec![
            (
                format!("Remind me about a tab on {}", day_words(day)),
                REMIND_ON,
            ),
            ("Go to today".into(), TODAY),
        ]
    }

    fn view_act(&self, s: &mut Server, client: ClientId, act: &str) {
        match act {
            REMIND_ON => {
                let drawn = s.mission_mut(client).map(|m| chosen_day(m));
                let day = drawn.unwrap_or_else(|| chosen_day(&s.own_mission(client, None)));
                remind_on_day(s, client, day);
            }
            TODAY => {
                let Some(m) = s.mission_mut(client) else {
                    return;
                };
                let day = today(m);
                choose_day(m, day);
                m.taken_at = None;
            }
            _ => {}
        }
    }

    /// The macOS app goes to today by itself.
    fn acts_in_the_app(&self, act: &str) -> bool {
        act == REMIND_ON
    }

    /// With its month drawn: h and l a day, j and k a week, H and L a
    /// month; Enter the chosen day's reminder's menu (its tab's), or on a
    /// day with none, says `m` sets one.
    fn key(&self, s: &mut Server, client: ClientId, m: &mut Mission, k: Key) -> bool {
        if !k.mods.is_empty() {
            return false;
        }
        let Some(view) = m.current().cloned() else {
            return false;
        };
        let day = chosen_day(m);
        let moved = nav::step(k);
        let days = moved
            .and_then(Move::cols)
            .or(moved.and_then(Move::rows).map(|r| 7 * r));
        let to = match k.code {
            KeyCode::Char('H') => Some(step(day, 0, -1)),
            KeyCode::Char('L') => Some(step(day, 0, 1)),
            _ => days.map(|d| step(day, d as i64, 0)),
        };
        if let Some(to) = to {
            choose_day(m, to);
            if m.focus.is_some() {
                m.focus = Some(Focus::Item);
            }
            return true;
        }
        let chosen = chosen(m, &view);
        let tab = chosen.and_then(|i| match view.data.items[i].target {
            Target::Tab(t) => Some(t),
            _ => None,
        });
        // What acts on the reminder the pane shows takes the cursor to it, so
        // the view keeps it chosen once it changes.
        if let Some(i) = chosen {
            m.cursor = i as isize;
        }
        match (k.code, tab) {
            (KeyCode::Enter, Some(_)) => {
                m.cursor = chosen.unwrap_or(0) as isize;
                s.mission_enter(client, m);
            }
            (KeyCode::Enter, None) => {
                let words = format!("No reminder on {}. m sets one.", day_words(day));
                s.say(Some(client), &words);
            }
            _ => return false,
        }
        true
    }
}

/// A day as the view's words have it: "Tue Mar 3".
fn day_words(day: Date) -> String {
    format!(
        "{} {} {}",
        remind::short_day(day.weekday()),
        remind::short_month(day.month()),
        day.day()
    )
}

/// The view's chosen day moved to `day` (today's kept as none, so the
/// view follows the clock past midnight), and its first reminder chosen.
pub fn choose_day(m: &mut Mission, day: Date) {
    m.reminders_day = (day != today(m)).then_some(day);
    let Some(view) = m.current() else {
        return;
    };
    let tz = &m.snap.tz;
    if let Some(i) = view.data.items.iter().position(|i| day_of(i, tz) == day) {
        m.cursor = i as isize;
    }
}

/// A tab to remind about on a day of the view, then its reminder's box
/// with that day at 9:00 typed in (today with nothing typed, and a day
/// gone by refused).
fn remind_on_day(s: &mut Server, client: ClientId, day: Date) {
    let tabs = s.sidebar_all_tabs();
    if tabs.is_empty() {
        return;
    }
    let today = crate::util::local_now().date();
    if day < today {
        s.say(Some(client), "That day has gone by.");
        return;
    }
    let rows = tabs
        .iter()
        .map(|t| PickItem {
            text: format!("{} {}", t.index, t.name),
            value: t.id.0.to_string(),
            ..PickItem::default()
        })
        .collect();
    // Today keeps the times offered; another day starts at 9:00 there.
    let typed = if day == today {
        String::new()
    } else {
        // With its year, so a day a year or more on stays that day.
        format!("{}-{:02}-{:02} 9am", day.year(), day.month(), day.day())
    };
    let picker = Picker::new(format!("Remind me about a tab on {}", day_words(day)), rows);
    s.pick(client, picker, move |server, client, picked| {
        let Some(picked) = picked else {
            return;
        };
        if let Some(tab) = picked.value.parse().ok().map(TabId) {
            server.remind_tab_with(client, tab, &typed);
        }
    });
}

/// Narrower than this, the pane goes under the month.
pub const BESIDE_AT: usize = 140;
/// Narrower than this, the months ahead drop from the end, then the
/// reminders' names in their days.
const ROOMY_AT: usize = 160;
/// The pane's share of 160 columns (36 of the board's 125), and its least.
const PANE_SHARE: usize = 46;
const PANE_LEAST: usize = 34;
/// The least a day's column is.
const DAY_LEAST: usize = 6;
/// What the view says with no reminder set.
pub const EMPTY: &str =
    "No reminders. Set one from a tab's menu or M-p's Remind me about this tab.";

/// The view's items: one per tab with a reminder, by its time, its data
/// the time (seconds), the note, the tab's number and name and whether it
/// came due.
pub fn items(tabs: &[TabModel], r: &Rules) -> Vec<Item> {
    let mut set: Vec<&TabModel> = tabs.iter().filter(|t| t.remind_at.is_some()).collect();
    set.sort_by_key(|t| (t.remind_at, t.index));
    set.into_iter()
        .map(|t| {
            let at = t.remind_at.unwrap_or(0);
            let due = model::reminder_due(t, r);
            let note = t.remind_note.clone().unwrap_or_default();
            let mut item = Item::new(
                format!("remind:{}", t.id.0),
                format!("{} {}", t.index, t.name),
            )
            .data(json!({
                "at": at,
                "note": note,
                "index": t.index,
                "name": t.name,
                "due": due,
            }));
            item.detail = if due {
                format!("came due · {note}")
            } else {
                format!("{} · {note}", crate::ui::when::until(at, r.now_ms))
            }
            .trim_end_matches(" · ")
            .to_string();
            item.time = Some(at * 1000);
            item.target = Target::Tab(t.id);
            item.state = if due { State::Attention } else { State::Idle };
            item
        })
        .collect()
}

fn at_of(item: &Item) -> i64 {
    item.data.get("at").and_then(Value::as_i64).unwrap_or(0)
}

fn due(item: &Item) -> bool {
    item.data.get("due").and_then(Value::as_bool) == Some(true)
}

fn index_of(item: &Item) -> usize {
    item.data.get("index").and_then(Value::as_u64).unwrap_or(0) as usize
}

fn name_of(item: &Item) -> &str {
    item.data.get("name").and_then(Value::as_str).unwrap_or("")
}

fn note_of(item: &Item) -> &str {
    item.data.get("note").and_then(Value::as_str).unwrap_or("")
}

fn zoned(at: i64, tz: &TimeZone) -> jiff::Zoned {
    Timestamp::from_second(at)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone())
}

/// The day a reminder is on.
pub fn day_of(item: &Item, tz: &TimeZone) -> Date {
    zoned(at_of(item), tz).date()
}

/// The bar's right with the view in front: "6 reminders · 1 came due".
pub fn bar_words(view: &View) -> String {
    let n = view.data.items.len();
    let came = view.data.items.iter().filter(|i| due(i)).count();
    let mut words = format!("{n} reminder{}", if n == 1 { "" } else { "s" });
    if came > 0 {
        words.push_str(&format!(" · {came} came due"));
    }
    words
}

/// Today, as the snapshot has it.
pub fn today(m: &Mission) -> Date {
    zoned(m.snap.now_secs, &m.snap.tz).date()
}

/// The chosen day: where the keys have moved it, else today.
pub fn chosen_day(m: &Mission) -> Date {
    m.reminders_day.unwrap_or_else(|| today(m))
}

/// What the detail's scroll is kept for: the day it shows and the
/// reminder drawn there, as it is set (a reminder set again over it opens
/// at its top).
pub fn scroll_key(m: &Mission, view: &View) -> String {
    let shown = chosen(m, view).map(|i| &view.data.items[i]);
    let (id, set) = shown.map_or(("", String::new()), |i| {
        (i.id.as_str(), format!("{} {}", at_of(i), note_of(i)))
    });
    format!("{id} {} {set}", chosen_day(m))
}

/// The chosen day's reminder, by its place in the view: the cursor's when
/// it is on that day, else the day's first.
pub fn chosen(m: &Mission, view: &View) -> Option<usize> {
    let day = chosen_day(m);
    let tz = &m.snap.tz;
    let on_day = |i: &usize| day_of(&view.data.items[*i], tz) == day;
    usize::try_from(m.cursor)
        .ok()
        .filter(|c| *c < view.data.items.len())
        .filter(on_day)
        .or_else(|| (0..view.data.items.len()).find(on_day))
}

/// The day `by` days from `day`, or the same day a month or more on
/// (`months`), its day of the month kept within the month.
pub fn step(day: Date, days: i64, months: i32) -> Date {
    let moved = if months != 0 {
        let first = day.first_of_month();
        let target = first
            .checked_add(jiff::Span::new().months(months))
            .unwrap_or(first);
        let last = target.last_of_month().day();
        Date::new(target.year(), target.month(), day.day().min(last)).unwrap_or(target)
    } else {
        day
    };
    moved
        .checked_add(jiff::Span::new().days(days))
        .unwrap_or(moved)
}

/// A row of the month: its spans and where clicks on it land.
type GridRow = (Vec<Span<'static>>, Vec<(usize, usize, Spot)>);

/// A line of the pane: its spans and where a click on it lands, by
/// columns from the pane's left.
#[derive(Default)]
struct PaneLine {
    spans: Vec<Span<'static>>,
    hits: Vec<(usize, usize, Spot)>,
}

impl PaneLine {
    fn of(spans: Vec<Span<'static>>) -> PaneLine {
        PaneLine {
            spans,
            hits: Vec::new(),
        }
    }
}

/// The month, its pane and the months ahead, from row `lines.len()`, and
/// where clicks land.
pub fn month(
    view: &View,
    m: &Mission,
    cols: usize,
    rows: usize,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) {
    let theme = &m.snap.theme;
    let tz = &m.snap.tz;
    let top = lines.len();
    let body = rows.saturating_sub(1 + top);
    let beside = cols >= BESIDE_AT;
    let pane_w = if beside {
        kit::beside(cols, PANE_SHARE, PANE_LEAST, 7 * (DAY_LEAST + 1))
    } else {
        0
    };
    let month_w = if pane_w > 0 { cols - pane_w - 3 } else { cols };
    let day = chosen_day(m);
    let today = today(m);
    let chosen = chosen(m, view);
    let items = &view.data.items;

    // The month's rows: its name, the weekdays, six weeks, the months ahead.
    let ahead_rows = 4;
    let fixed = 2;
    // Under the month, the chosen day's reminder and its keys keep their
    // rows: the months ahead give way first, then the weeks but the chosen
    // day's.
    let (band, ahead, weeks) = if beside {
        let band = body.saturating_sub(fixed + ahead_rows) / 6;
        if band >= 2 {
            (band, true, 6)
        } else {
            ((body.saturating_sub(fixed) / 6).max(2), false, 6)
        }
    } else {
        let side = pane_lines(view, m, cols.saturating_sub(2), false).len() + 2;
        let room = body.saturating_sub(fixed + side);
        if room >= 6 * 2 + ahead_rows {
            (((room - ahead_rows) / 6).clamp(2, 4), true, 6)
        } else if room >= 6 * 2 {
            ((room / 6).clamp(2, 4), false, 6)
        } else {
            (room.clamp(2, 4), false, 1)
        }
    };
    let mut grid: Vec<GridRow> = Vec::new();

    // The month's name, and its keys at the right.
    let name = format!(
        "{} {}",
        remind::MONTHS[(day.month() - 1) as usize],
        day.year()
    );
    let mut head = kit::label(&name, Tone::Text, None, month_w, theme);
    head.truncate(2);
    let keys = kit::hints(&[("H L", "month")], theme);
    let gap = month_w.saturating_sub(kit::spans_width(&head) + kit::spans_width(&keys) + 1);
    if gap > 1 {
        head.push(Span::raw(" ".repeat(gap)));
        head.extend(keys);
    }
    grid.push((kit::fit(head, month_w, Style::new()), Vec::new()));

    // The weekdays across, a column each.
    let day_cols: Vec<(usize, usize)> = kit::columns(
        &[Col::Stretch {
            weight: 1,
            min: DAY_LEAST,
            max: None,
        }; 7],
        month_w.saturating_sub(1),
        1,
        &[],
    )
    .into_iter()
    .map(|c| c.map(|(x, w)| (x + 1, w)).unwrap_or((0, 0)))
    .collect();
    let mut weekdays = Vec::new();
    for (i, wd) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
        .iter()
        .enumerate()
    {
        kit::place(
            &mut weekdays,
            vec![Span::styled(*wd, Tone::Dim.bold(theme))],
            day_cols[i],
        );
    }
    grid.push((kit::fit(weekdays, month_w, Style::new()), Vec::new()));

    // Six weeks from the Monday on or before the first.
    let first = day.first_of_month();
    let start = first
        .checked_sub(jiff::Span::new().days(first.weekday().to_monday_zero_offset() as i64))
        .unwrap_or(first);
    let narrow_names = cols < ROOMY_AT;
    let border = Style::new().fg(kit::border(theme));
    let red = Style::new().fg(Color::Indexed(196));
    // One week only: the chosen day's.
    let from = if weeks == 1 {
        (day.since(start).map_or(0, |d| d.get_days()) / 7) as usize
    } else {
        0
    };
    for week in from..from + weeks {
        let days: Vec<Date> = (0..7)
            .map(|d| step(start, (week * 7 + d) as i64, 0))
            .collect();
        let row_y = grid.len();
        // The rule with each day's number on it.
        let mut rule = Vec::new();
        let mut rule_hits = Vec::new();
        for (d, date) in days.iter().enumerate() {
            let (x, w) = day_cols[d];
            if w == 0 {
                continue;
            }
            let number = date.day().to_string();
            let is_today = *date == today;
            let piece = if is_today { red } else { border };
            let number_style = if *date == day {
                Style::new()
                    .bg(kit::Surface::Chosen.color(theme))
                    .fg(theme.bright)
                    .add_modifier(Modifier::BOLD)
            } else if is_today {
                red.add_modifier(Modifier::BOLD)
            } else if date.month() != day.month() {
                Tone::Faint.style(theme)
            } else {
                Tone::Dim.style(theme)
            };
            let spans = vec![
                Span::styled("┄", piece),
                Span::styled(number.clone(), number_style),
                Span::styled(
                    "┄".repeat(w.saturating_sub(1 + number.len())),
                    if is_today { red } else { border },
                ),
            ];
            kit::place(&mut rule, spans, (x, w));
            rule_hits.push((x, x + w - 1, Spot::Day(*date)));
        }
        grid.push((kit::fit(rule, month_w, Style::new()), rule_hits));
        // Each day's reminders, a row each.
        let per_day: Vec<Vec<usize>> = days
            .iter()
            .map(|date| {
                (0..items.len())
                    .filter(|i| day_of(&items[*i], tz) == *date)
                    .collect()
            })
            .collect();
        for r in 0..band.saturating_sub(1) {
            let mut line = Vec::new();
            let mut row_hits = Vec::new();
            for (d, date) in days.iter().enumerate() {
                let (x, w) = day_cols[d];
                if w == 0 {
                    continue;
                }
                let these = &per_day[d];
                let room = band - 1;
                let more = these.len() > room && r == room - 1;
                if more {
                    let n = these.len() - (room - 1);
                    kit::place(
                        &mut line,
                        vec![Span::styled(format!(" +{n}"), Tone::Dim.style(theme))],
                        (x, w),
                    );
                    row_hits.push((x, x + w - 1, Spot::Day(*date)));
                    continue;
                }
                let Some(&i) = these.get(r) else {
                    row_hits.push((x, x + w - 1, Spot::Day(*date)));
                    continue;
                };
                // Chosen, or lit under the mouse.
                let lit = chosen == Some(i) || m.hover == Some(Spot::Index(i as isize));
                let event = event_line(&items[i], m, w, narrow_names, lit);
                kit::place(&mut line, event, (x, w));
                row_hits.push((x, x + w - 1, Spot::Index(i as isize)));
            }
            grid.push((kit::fit(line, month_w, Style::new()), row_hits));
        }
        let _ = row_y;
    }
    // C-d and C-u page by the weeks' rows the board shows, a week's band
    // apart, the weeks past the ones drawn included.
    let first_week = top + 2;
    let rows = (weeks * band).min(body.saturating_sub(2)) as u16;
    hits.push(page::mark(first_week, Paged::Rows { panel: false, rows }));
    for n in -42..(from + weeks + 6) as i64 * 7 {
        let date = step(start, n, 0);
        let row = (n.div_euclid(7) - from as i64) * band as i64;
        let stop = Stop::Day(date);
        hits.push(page::mark(
            first_week,
            Paged::Stop {
                stop,
                row: row as i32,
            },
        ));
    }

    // The months ahead: twelve from this one, the one shown lit.
    if ahead {
        grid.push((vec![kit::rule(month_w, theme)], Vec::new()));
        grid.push((
            kit::label("The months ahead", Tone::Dim, None, month_w, theme),
            Vec::new(),
        ));
        let this = today.first_of_month();
        let months: Vec<Date> = (0..12).map(|i| step(this, 0, i)).collect();
        let mut specs: Vec<Col> = months
            .iter()
            .map(|_| Col::Stretch {
                weight: 1,
                min: 8,
                max: None,
            })
            .collect();
        specs.push(Col::Right { natural: 1, cap: 1 });
        let drop: Vec<usize> = if cols < ROOMY_AT {
            (0..12).rev().chain([12]).collect()
        } else {
            vec![12]
        };
        let placed = kit::columns(&specs, month_w.saturating_sub(1), 1, &drop);
        let mut years = Vec::new();
        let mut chips = Vec::new();
        let mut chip_hits = Vec::new();
        for (i, month) in months.iter().enumerate() {
            let Some((x, w)) = placed[i] else {
                continue;
            };
            let x = x + 1;
            if i == 0 || month.month() == 1 {
                kit::place(
                    &mut years,
                    vec![Span::styled(
                        month.year().to_string(),
                        Tone::Faint.style(theme),
                    )],
                    (x, w),
                );
            }
            let n = items
                .iter()
                .filter(|it| day_of(it, tz).first_of_month() == *month)
                .count();
            let words = if n > 0 {
                format!("{} {n}", remind::short_month(month.month()))
            } else {
                remind::short_month(month.month()).to_string()
            };
            let shown = month.year() == day.year() && month.month() == day.month();
            let tone = if shown {
                Tone::Accent
            } else if n > 0 {
                Tone::Working
            } else {
                Tone::Faint
            };
            let mut chip = kit::chip(&words, tone, m.snap.caps, theme);
            if shown {
                chip = chip
                    .into_iter()
                    .map(|s| {
                        let style = s.style.add_modifier(Modifier::BOLD);
                        Span::styled(s.content, style)
                    })
                    .collect();
            }
            kit::place(&mut chips, chip, (x, w));
            chip_hits.push((x, x + w - 1, Spot::Day(*month)));
        }
        if let Some((x, _)) = placed[12] {
            let x = x + 1;
            kit::place(
                &mut chips,
                vec![Span::styled("›", Tone::Accent.bold(theme))],
                (x, 1),
            );
            chip_hits.push((x, x, Spot::Day(step(this, 0, 12))));
        }
        grid.push((kit::fit(years, month_w, Style::new()), Vec::new()));
        grid.push((kit::fit(chips, month_w, Style::new()), chip_hits));
    }

    // The pane: beside the month, else under it.
    let alone = beside || m.alone.contains(&crate::mission::reminders::ID);
    let mut pane = pane_lines(
        view,
        m,
        if beside {
            pane_w
        } else {
            cols.saturating_sub(2)
        },
        alone,
    );
    let mut out: Vec<GridRow> = Vec::new();
    // A detail taller than the board scrolls beside it, as a pane beside
    // any board does (J and K, the wheel, C-d and C-u, its scroll bar), a
    // column narrower for the bar.
    if pane_w > 0 && pane.len() > body {
        pane = pane_lines(view, m, pane_w - 1, alone);
    }
    let last = pane.len().saturating_sub(body);
    let mut bar = Vec::new();
    if pane_w > 0 {
        let top_line = m.side_top().min(last);
        let x = month_w + 3 + pane_w - 1;
        bar = super::render::pane_bar((pane.len(), top_line, body), (x, top), hits, m);
        pane = pane.into_iter().skip(top_line).collect();
    }
    let pane_w = pane_w - usize::from(!bar.is_empty());
    if pane_w > 0 {
        let height = body.max(grid.len());
        for r in 0..height {
            let (mut spans, mut row_hits) = grid
                .get(r)
                .cloned()
                .unwrap_or_else(|| (vec![Span::raw(" ".repeat(month_w))], Vec::new()));
            spans = kit::fit(spans, month_w, Style::new());
            spans.push(Span::raw(" "));
            spans.push(kit::rule_v(theme));
            spans.push(Span::raw(" "));
            let x0 = month_w + 3;
            match pane.get(r) {
                Some(p) => {
                    spans.extend(kit::fit(p.spans.clone(), pane_w, Style::new()));
                    row_hits.extend(p.hits.iter().map(|(a, b, s)| (a + x0, b + x0, *s)));
                }
                None => spans.push(Span::raw(" ".repeat(pane_w))),
            }
            if let Some(cell) = bar.get(r) {
                spans.push(cell.clone());
            }
            // After the detail's own clicks, which a click on their row
            // finds first.
            if r < body {
                row_hits.push((x0, cols.saturating_sub(1), Spot::Side(last)));
            }
            out.push((spans, row_hits));
        }
    } else {
        out.extend(grid);
        out.push((vec![kit::rule(cols, theme)], Vec::new()));
        // Under the month, the detail scrolls in the rows left, as a pane
        // stacked under a board does, its bar at the right edge.
        let room = body.saturating_sub(out.len());
        let last = pane.len().saturating_sub(room);
        let top_line = m.side_top().min(last);
        let bar_at = (cols.saturating_sub(1), top + out.len());
        let bar = super::render::pane_bar((pane.len(), top_line, room), bar_at, hits, m);
        for (r, p) in pane.into_iter().skip(top_line).take(room).enumerate() {
            let mut spans = vec![Span::raw(" ")];
            spans.extend(p.spans);
            spans = kit::fit(spans, cols.saturating_sub(1), Style::new());
            spans.extend(bar.get(r).cloned());
            let mut row_hits: Vec<_> = p.hits.iter().map(|(a, b, s)| (a + 1, b + 1, *s)).collect();
            row_hits.push((1, cols.saturating_sub(1), Spot::Side(last)));
            out.push((spans, row_hits));
        }
    }
    for (r, (spans, row_hits)) in out.into_iter().take(body).enumerate() {
        let y = (top + r) as u16;
        for (x0, x1, spot) in row_hits {
            hits.push(HitBox {
                y,
                x0: x0 as u16,
                x1: x1 as u16,
                spot,
            });
        }
        lines.push(Line {
            spans: kit::fit(spans, cols, Style::new()),
            fill: None,
        });
    }
}

/// The tab an item is the reminder of, among those the snapshot holds.
fn tab_of<'a>(item: &Item, m: &'a Mission) -> Option<&'a TabModel> {
    let Target::Tab(id) = item.target else {
        return None;
    };
    m.snap
        .all_tabs
        .iter()
        .chain(m.snap.tabs.iter())
        .find(|t| t.id == id)
}

/// The tone a reminder is drawn in: due, the needs-you tone; else its
/// tab's state's.
fn tone_of(item: &Item, m: &Mission) -> Tone {
    if due(item) {
        return Tone::Needs;
    }
    match tab_of(item, m) {
        Some(t) => {
            Mark::of_badge(model::badge_state(t, &m.snap.rules))
                .look()
                .1
        }
        None => Tone::Dim,
    }
}

/// The tab's number in its tab color, bold.
fn number_style(item: &Item, m: &Mission) -> Style {
    let color = tab_of(item, m)
        .and_then(|t| t.color)
        .map(Color::from)
        .unwrap_or(m.snap.theme.bright);
    Style::new().fg(color).add_modifier(Modifier::BOLD)
}

/// A reminder in its day: an event a row tall, the tab's number in its
/// tab color, then its name (left out when the screen is narrow).
fn event_line(
    item: &Item,
    m: &Mission,
    w: usize,
    narrow: bool,
    chosen: bool,
) -> Vec<Span<'static>> {
    let theme = &m.snap.theme;
    let number = index_of(item).to_string();
    let title = if narrow {
        number.clone()
    } else {
        format!("{number} {}", name_of(item))
    };
    let mut line = kit::event(&title, "", tone_of(item, m), w, 1, false, chosen, theme)
        .into_iter()
        .next()
        .unwrap_or_default();
    // The number takes its tab's color, on the event's own background.
    if let Some(words) = line.get(1).cloned()
        && words.content.starts_with(&number)
    {
        let bg = words.style.bg;
        let rest = words.content[number.len()..].to_string();
        let mut style = number_style(item, m);
        style.bg = bg;
        line.splice(
            1..2,
            [
                Span::styled(number.clone(), style),
                Span::styled(rest, words.style),
            ],
        );
    }
    line
}

/// What the pane shows: the chosen day's reminder with its keycaps, then,
/// when `lists`, this month's reminders and the later ones.
fn pane_lines(view: &View, m: &Mission, w: usize, lists: bool) -> Vec<PaneLine> {
    let theme = &m.snap.theme;
    let tz = &m.snap.tz;
    let caps = m.snap.caps;
    let items = &view.data.items;
    let day = chosen_day(m);
    let now = zoned(m.snap.now_secs, tz);
    let mut out: Vec<PaneLine> = Vec::new();
    let title = format!(
        "{:?}, {} {}",
        day.weekday(),
        remind::MONTHS[(day.month() - 1) as usize],
        day.day()
    );
    let lit = |key: Key| match (m.hover, m.focus) {
        (Some(Spot::Key(k)), _) | (_, Some(super::Focus::Key(k))) => k == key,
        _ => false,
    };
    let keycaps = |pairs: &[(&str, KeyCode, &str)]| -> PaneLine {
        let mut line = PaneLine::default();
        for (label, code, what) in pairs {
            let key = Key::new(*code, Mods::NONE);
            let x = kit::spans_width(&line.spans);
            let cap = kit::keycap(label, what, lit(key), caps, theme);
            let cw = kit::spans_width(&cap);
            line.spans.extend(cap);
            line.hits
                .push((x, (x + cw).saturating_sub(2), Spot::Key(key)));
        }
        line
    };
    match chosen(m, view) {
        Some(i) => {
            let item = &items[i];
            let at = at_of(item);
            let facts = if due(item) {
                let mut f = kit::chip("due", Tone::Needs, caps, theme);
                f.push(Span::styled(
                    format!("came due {}", remind::said_from(at, &now)),
                    Tone::Dim.style(theme),
                ));
                f
            } else {
                vec![Span::styled(
                    format!(
                        "{} · {}",
                        zoned(at, tz).strftime("%-I:%M %p"),
                        remind::left(at, m.snap.now_secs)
                    ),
                    Tone::Dim.style(theme),
                )]
            };
            out.extend(
                kit::pane(&title, facts, w, theme)
                    .into_iter()
                    .map(PaneLine::of),
            );
            let mut tab = Vec::new();
            match tab_of(item, m) {
                Some(t) => {
                    let badge = model::badge_state(t, &m.snap.rules);
                    tab.push(kit::mark(Mark::of_badge(badge), m.snap.frame, theme));
                    tab.push(Span::raw(" "));
                    tab.push(Span::styled(
                        index_of(item).to_string(),
                        number_style(item, m),
                    ));
                    tab.push(Span::styled(
                        format!(" {}", name_of(item)),
                        Tone::Text.bold(theme),
                    ));
                    let state = model::state_only(t, &m.snap.rules);
                    if !state.is_empty() {
                        tab.push(Span::styled(format!("  {state}"), Tone::Dim.style(theme)));
                    }
                }
                None => {
                    tab.push(Span::styled(
                        index_of(item).to_string(),
                        number_style(item, m),
                    ));
                    tab.push(Span::styled(
                        format!(" {}", name_of(item)),
                        Tone::Text.bold(theme),
                    ));
                }
            }
            out.push(PaneLine::of(kit::fit(tab, w, Style::new())));
            let note = note_of(item);
            if !note.is_empty() {
                out.extend(
                    text::wrap(note, w)
                        .into_iter()
                        .map(|l| PaneLine::of(vec![Span::styled(l, Tone::Text.style(theme))])),
                );
            }
            out.push(PaneLine::default());
            out.push(keycaps(&[(
                "Enter",
                KeyCode::Enter,
                "Go there, change or clear it",
            )]));
        }
        None => {
            let facts = vec![Span::styled(
                if items.is_empty() {
                    "no reminders".to_string()
                } else {
                    "nothing this day".to_string()
                },
                Tone::Dim.style(theme),
            )];
            out.extend(
                kit::pane(&title, facts, w, theme)
                    .into_iter()
                    .map(PaneLine::of),
            );
            if items.is_empty() {
                out.extend(
                    text::wrap(EMPTY, w)
                        .into_iter()
                        .map(|l| PaneLine::of(vec![Span::styled(l, Tone::Dim.style(theme))])),
                );
            }
            out.push(PaneLine::default());
            out.push(keycaps(&[(
                "m",
                KeyCode::Char('m'),
                "Remind me about a tab this day",
            )]));
        }
    }
    if !lists || items.is_empty() {
        return out;
    }
    let month = day.first_of_month();
    let this: Vec<usize> = (0..items.len())
        .filter(|i| day_of(&items[*i], tz).first_of_month() == month)
        .collect();
    let later: Vec<usize> = (0..items.len())
        .filter(|i| day_of(&items[*i], tz).first_of_month() > month)
        .collect();
    let chosen = chosen(m, view);
    for (label, these) in [("This month", this), ("Later", later)] {
        if these.is_empty() {
            continue;
        }
        out.push(PaneLine::default());
        out.push(PaneLine::of(kit::label(
            label,
            Tone::Dim,
            Some(these.len()),
            w,
            theme,
        )));
        for i in these {
            out.push(list_row(&items[i], m, w, chosen == Some(i), i));
        }
    }
    out
}

/// A row of This month or Later: the day, the tab's number and name, the
/// time at the right (or a "due" chip in its place).
fn list_row(item: &Item, m: &Mission, w: usize, chosen: bool, i: usize) -> PaneLine {
    let theme = &m.snap.theme;
    let tz = &m.snap.tz;
    let z = zoned(at_of(item), tz);
    let day = format!(
        "{} {} {}",
        remind::short_day(z.weekday()),
        remind::short_month(z.month()),
        z.day()
    );
    let time = z.strftime("%-I:%M %p").to_string();
    let right: Vec<Span<'static>> = if due(item) {
        kit::chip("due", Tone::Needs, m.snap.caps, theme)
    } else {
        vec![Span::styled(time, Tone::Dim.style(theme))]
    };
    let number = index_of(item).to_string();
    let cols = kit::columns(
        &[
            Col::Fixed {
                min: 0,
                natural: width(&day),
                cap: 12,
            },
            Col::Fixed {
                min: 0,
                natural: width(&number),
                cap: 4,
            },
            Col::Stretch {
                weight: 1,
                min: 4,
                max: None,
            },
            Col::Right { natural: 9, cap: 9 },
        ],
        w.saturating_sub(1),
        1,
        &[2],
    );
    let mut line = Vec::new();
    let name_style = if chosen {
        Style::new().fg(theme.bright).add_modifier(Modifier::BOLD)
    } else {
        Tone::Text.style(theme)
    };
    if let Some(c) = cols[0] {
        kit::place(
            &mut line,
            vec![Span::styled(day, Tone::Dim.style(theme))],
            (c.0 + 1, c.1),
        );
    }
    if let Some(c) = cols[1] {
        kit::place(
            &mut line,
            vec![Span::styled(number, number_style(item, m))],
            (c.0 + 1, c.1),
        );
    }
    if let Some(c) = cols[2] {
        kit::place(
            &mut line,
            vec![Span::styled(cut(name_of(item), c.1), name_style)],
            (c.0 + 1, c.1),
        );
    }
    if let Some(c) = cols[3] {
        let rw = kit::spans_width(&right);
        let x = (c.0 + 1 + c.1).saturating_sub(rw);
        kit::place(&mut line, right, (x, rw));
    }
    let mut line = kit::fit(line, w, Style::new());
    let lit = m.hover == Some(Spot::Index(i as isize));
    if chosen || lit {
        let bg = if chosen {
            kit::Surface::Chosen.color(theme)
        } else {
            kit::Surface::Panel.color(theme)
        };
        line = line
            .into_iter()
            .map(|s| {
                let style = if s.style.bg.is_none() {
                    s.style.bg(bg)
                } else {
                    s.style
                };
                Span::styled(s.content, style)
            })
            .collect();
    }
    PaneLine {
        spans: line,
        hits: vec![(0, w.saturating_sub(1), Spot::Index(i as isize))],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::TabId;

    fn tab(n: u32, name: &str, at: Option<i64>) -> TabModel {
        let mut t = TabModel::new(TabId(n), n as usize, name);
        t.remind_at = at;
        t.remind_note = Some(format!("about {name}"));
        t
    }

    #[test]
    fn a_reminder_per_tab_in_time_order_with_whether_it_came_due() {
        let mut r = crate::sidebar::model::tests::rules();
        r.now_ms = 1_000_000 * 1000;
        let tabs = vec![
            tab(1, "later", Some(1_000_000 + 7200)),
            tab(2, "none", None),
            tab(3, "due", Some(1_000_000 - 60)),
        ];
        let items = items(&tabs, &r);
        let names: Vec<&str> = items.iter().map(name_of).collect();
        assert_eq!(names, ["due", "later"]);
        assert!(due(&items[0]));
        assert!(!due(&items[1]));
        assert_eq!(items[0].target, Target::Tab(TabId(3)));
        assert_eq!(note_of(&items[1]), "about later");
    }

    #[test]
    fn c_d_and_c_u_walk_weeks_with_no_reminder_by_their_drawn_rows() {
        use crate::items::ViewData;
        use crate::mission::{HitBox, Spot};
        let view = View {
            id: ID,
            title: "Reminders".into(),
            data: ViewData::default(),
            loaded: true,
        };
        let mut m = crate::mission::render::tests::mission(vec![], vec![view]);
        m.view = 1;
        // The month's six weeks as its board lays them out, two rows each:
        // twelve rows, so half a page is three weeks.
        let first = Date::new(2026, 3, 2).unwrap();
        let on = |n: i64| first.checked_add(jiff::Span::new().days(n)).unwrap();
        m.hits.push(page::mark(
            2,
            Paged::Rows {
                panel: false,
                rows: 12,
            },
        ));
        for n in -42..84 {
            let (stop, row) = (Stop::Day(on(n)), (n.div_euclid(7) * 2) as i32);
            m.hits.push(page::mark(2, Paged::Stop { stop, row }));
        }
        // A reminder's row in the grid, which a step never measures from.
        m.hits.push(HitBox {
            y: 3,
            x0: 0,
            x1: 4,
            spot: Spot::Index(0),
        });
        choose_day(&mut m, on(1));
        let week = |m: &mut Mission, k: Key| {
            let Some(by) = nav::step(k).and_then(Move::rows) else {
                return false;
            };
            choose_day(m, step(chosen_day(m), 7 * by as i64, 0));
            true
        };
        crate::mission::page::half_page(&mut m, 1, week);
        assert_eq!(chosen_day(&m), on(22), "three weeks on");
        crate::mission::page::half_page(&mut m, -1, week);
        assert_eq!(chosen_day(&m), on(1), "and back");
    }

    #[test]
    fn a_month_on_keeps_the_day_within_the_month() {
        let d = Date::new(2026, 1, 31).unwrap();
        assert_eq!(step(d, 0, 1), Date::new(2026, 2, 28).unwrap());
        assert_eq!(step(d, 7, 0), Date::new(2026, 2, 7).unwrap());
        assert_eq!(step(d, 0, -2), Date::new(2025, 11, 30).unwrap());
    }
}
