//! A filterable list, what fzf was in the popups (the palette, the pickers),
//! drawn as tmux/fzf-style.sh made fzf look: a prompt and what is typed at
//! the top, the count matched under it, the rows below, the chosen row on
//! the highlight with a yellow bold `›` and its text bright and bold, the
//! letters matched in colour81, and the keys dim at the bottom.
//!
//! Matching is nucleo-matcher's: fuzzy by default, or each word typed as it
//! is written (`exact`), as palette.sh ran fzf with `--exact`, so "shape"
//! doesn't match the letters scattered through "Close the pane". Rows that
//! match are shown best first, or in the order a list gives them
//! (`order`), as palette.sh ranked its rows itself on every keystroke, or
//! in the order they were given (`keep_order`), for a list whose order says
//! something, as the notes' newest first: the rows holding each word typed
//! as it is written first, then those matched only as scattered letters,
//! so a row matched loosely never leads one matched as written.
//!
//! Each row has its text, tags (matched too, and dimmed) and a key (shown
//! in a column of its own at the end): the columns are fitted to the box,
//! a text or tags too long for theirs cut with an ellipsis, so every row's
//! tags and key line up.
//!
//! A list that takes what is typed as well as its rows (`free`, as fzf's
//! `--print-query` let pick-dir.zsh take a path typed in) gives back the
//! text typed when Enter finds no row matching it, or at once on Alt-Enter.
//!
//! A row that is off is shown dim and never taken. In a list whose off rows
//! are headings among its rows (`headings`), the moving keys never stop on
//! one, and with the kit each is drawn as its label atom, a number in its
//! key as the label's count (board 126).
//!
//! A list may hold rows found only by typing (`searched_from`), as "Open a
//! file from this pane" holds the repository's files after the screen's:
//! they show only once something is typed, and the count is of the rest
//! until then.
//!
//! A list may show the chosen row whole below the rows (`previews`, as
//! fzf's `--preview` window at the bottom showed wtn-open.zsh's item), when
//! a row is cut to one line of something longer, or beside them
//! (`beside`, as Notes' finder shows the note chosen), the box then taking
//! more of the screen.
//! A list may do a second thing with a row (`also`), as fzf's `--expect
//! ctrl-o` let link-view.sh open a link it would otherwise read: Ctrl-O
//! takes the row for that, and the keys row names both.
//!
//! A list may take several rows (`multi`, as fzf's `--multi`): Tab marks
//! the chosen row, or unmarks it, and moves down, Shift-Tab the same moving
//! up, and Enter takes the rows marked, in the list's order, or the chosen
//! one when none is. The marks stay while what is typed changes.
//!
//! Up and Down (C-p and C-n, C-j, Tab and Shift-Tab but in a list that
//! marks, the wheel) move; Enter picks; Esc or C-c closes; what is typed is
//! a `ui::field`, edited as every box's is (C-k deleting to its end), and
//! a click on it puts its cursor there. A click moves to a row and a second click on it picks it, as fzf
//! does; a click outside closes the list; the row under the mouse is lit.

use std::time::{Duration, Instant};

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;

use crate::Look;
use crate::describe::{self, Act, Described, Fact};
use crate::draw::{self, BoxLine, BoxSpec, Drawn, Gesture, Hit, Place};
use crate::field::{Edit, Field};
use crate::input::{Key, KeyCode, Mods, Mouse, MouseButton, MouseKind};
use crate::kit::{self, Tone};
use crate::overlay::{Outcome, Overlay, Step};

/// Two clicks on a row this close together pick it.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// The widest the tags and the key columns get.
const TAGS_MAX: usize = 24;
const KEY_MAX: usize = 10;
/// The narrowest the text gets before the tags give way (palette.sh's 30).
const TEXT_MIN: usize = 30;

/// One row of a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickItem {
    pub text: String,
    /// Words about it (`#panes #split`), dimmed and matched as any other.
    pub tags: String,
    /// A key that does the same, in a column of its own.
    pub key: String,
    /// What picking it gives back.
    pub value: String,
    /// Shown, dimmed, but not taken: passed over by the moving keys and
    /// the wheel, never chosen as the list opens, and Enter or a click on
    /// it does nothing (a draft PR in "Review a contributor's PR").
    pub off: bool,
}

impl PickItem {
    pub fn new(text: impl Into<String>, value: impl Into<String>) -> PickItem {
        PickItem {
            text: text.into(),
            value: value.into(),
            ..PickItem::default()
        }
    }

    /// What is matched: the text, the tags and the key, a space between.
    pub fn haystack(&self) -> String {
        format!("{} {} {}", self.text, self.tags, self.key)
    }
}

/// An item picked: where it is in the list given, its value, and what was
/// typed before it was. From a `free` list, what was typed alone has the
/// index `TYPED` and the text typed as its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub index: usize,
    pub value: String,
    pub query: String,
}

/// Orders the rows that matched what is typed: given the query and the
/// matched items' indices (in the list's order, or as `keep_order` puts
/// them), the order to show them in.
pub type Order = Box<dyn Fn(&str, &[usize]) -> Vec<usize> + Send>;

/// The index a `free` list gives what was typed, picked in place of a row.
pub const TYPED: usize = usize::MAX;

pub struct Picker {
    kind: &'static str,
    title: String,
    prompt: String,
    items: Vec<PickItem>,
    query: String,
    /// What is typed, as a field; `query` is its text.
    field: Field,
    /// The columns the field was last drawn in, and where on its line
    /// they start, for a click on it.
    field_at: (usize, usize),
    exact: bool,
    free: bool,
    order: Option<Order>,
    /// The rows matched kept in the list's order, not best match first.
    kept: bool,
    matcher: Matcher,
    /// What Enter does and what Ctrl-O does, for a list that does two
    /// things with a row, named on the keys row.
    also: Option<(String, String)>,
    /// The rows shown, in order: the item and the grapheme indices matched
    /// in its haystack.
    shown: Vec<(usize, Vec<u32>)>,
    cursor: usize,
    top: usize,
    hover: Option<usize>,
    last_click: Option<(Instant, usize)>,
    drawn: Option<Drawn>,
    /// Its scroll bar's thumb being dragged, from where (`kit::scroll_grab`).
    dragging: Option<crate::kit::Grab>,
    /// How many rows the last draw had room for.
    room: usize,
    /// Each item's text whole, by its place in `items`, shown under the
    /// rows for the chosen one; none when empty.
    previews: Vec<String>,
    /// The previews go beside the rows rather than under them.
    beside: bool,
    /// Lines said under the count, dimmed, as fzf's `--header`.
    header: Vec<String>,
    /// Only each row's text matched, not its tags or key (fzf's `--nth`).
    text_only: bool,
    /// Whether rows can be marked and taken together, and the items marked,
    /// by their place in `items`.
    multi: bool,
    marked: Vec<usize>,
    /// Drawn with UX 2.0's atoms, and whether the kit's half circles are
    /// written (src/mux/graphics.rs's `round_ends`); none for fzf's look.
    kit: Option<bool>,
    /// The rows that are off are headings: the moving keys never stop on
    /// one.
    headings: bool,
    /// A tag column under six columns is drawn when its tags fit whole.
    short_tags: bool,
    /// The items from this place on show only once something is typed.
    searched_from: Option<usize>,
}

impl Picker {
    pub fn new(title: impl Into<String>, items: Vec<PickItem>) -> Picker {
        let mut picker = Picker {
            kind: "picker",
            title: title.into(),
            prompt: "> ".into(),
            items,
            query: String::new(),
            field: Field::new(),
            field_at: (0, 0),
            exact: false,
            free: false,
            order: None,
            kept: false,
            matcher: Matcher::new(Config::DEFAULT),
            also: None,
            shown: Vec::new(),
            cursor: 0,
            top: 0,
            hover: None,
            last_click: None,
            drawn: None,
            dragging: None,
            room: 10,
            previews: Vec::new(),
            beside: false,
            header: Vec::new(),
            text_only: false,
            multi: false,
            marked: Vec::new(),
            kit: None,
            headings: false,
            short_tags: false,
            searched_from: None,
        };
        picker.refilter();
        picker
    }

    /// The kind of overlay it is to the server ("palette" for M-p's).
    pub fn named(mut self, kind: &'static str) -> Picker {
        self.kind = kind;
        self
    }

    /// What the prompt says before what is typed.
    pub fn prompt(mut self, prompt: impl Into<String>) -> Picker {
        self.prompt = prompt.into();
        self
    }

    /// Each word typed matched as it is written, not as letters scattered
    /// through a row.
    pub fn exact(mut self) -> Picker {
        self.exact = true;
        self.refilter();
        self
    }

    /// What is typed taken too: Enter with no row matching it, or Alt-Enter
    /// whatever matches, gives it back (`TYPED`).
    pub fn free(mut self) -> Picker {
        self.free = true;
        self
    }

    /// A second thing done with a row, on Ctrl-O (`Outcome::PickedAlso`):
    /// `enter` says what Enter does and `other` what Ctrl-O does.
    pub fn also(mut self, enter: impl Into<String>, other: impl Into<String>) -> Picker {
        self.also = Some((enter.into(), other.into()));
        self
    }

    /// The rows matched shown in this order rather than best match first.
    pub fn order(mut self, order: Order) -> Picker {
        self.order = Some(order);
        self.refilter();
        self
    }

    /// The rows matched kept in the order the list was given in rather than
    /// best match first, as fzf's `--no-sort`: those holding every word
    /// typed as it is written, then those matched only as letters scattered
    /// through them, each in the list's order. An `order` given too is
    /// handed the rows so.
    pub fn keep_order(mut self) -> Picker {
        self.kept = true;
        self.refilter();
        self
    }

    /// Tags shorter than six columns drawn when they fit whole ("now"),
    /// for a list whose tags are a mark rather than words to search by;
    /// without it a tag column that narrow is left out.
    pub fn short_tags(mut self) -> Picker {
        self.short_tags = true;
        self
    }

    /// The cursor put, as it opens, on the item at `at` in the list given
    /// rather than on the first row; what is typed puts it back on the
    /// first row matched. Left where it is for an item that is off or not
    /// shown.
    pub fn start_on(mut self, at: usize) -> Picker {
        if let Some(row) = self.shown.iter().position(|(i, _)| *i == at)
            && self.takes(row)
        {
            // The draw scrolls it into view, by the room it then has.
            self.cursor = row;
        }
        self
    }

    /// The rows that are off taken as headings among the rows, which the
    /// moving keys and the wheel never stop on: Up on the first row under
    /// one goes round to the last row, and the heading stays in view above
    /// its rows. Without it, the keys reach a row that is off when no row
    /// that can be taken is left that way.
    pub fn headings(mut self) -> Picker {
        self.headings = true;
        self
    }

    /// The items from `at` on shown only once something is typed: rows
    /// to search rather than to read down (a repository's files).
    pub fn searched_from(mut self, at: usize) -> Picker {
        self.searched_from = Some(at);
        self.refilter();
        self
    }

    /// How many items there are to show: those found only by typing
    /// count once something is typed.
    fn total(&self) -> usize {
        match self.searched_from {
            Some(at) if self.query.trim().is_empty() => at.min(self.items.len()),
            _ => self.items.len(),
        }
    }

    /// The rows given anew while it is up, as a list filled in as its
    /// sources answer: what is typed is kept, and the row chosen stays
    /// chosen while it is there.
    pub fn set_items(&mut self, items: Vec<PickItem>) {
        let chosen = self.chosen().map(|i| i.value.clone());
        let marked: Vec<String> = self
            .marked
            .iter()
            .filter_map(|i| self.items.get(*i).map(|it| it.value.clone()))
            .collect();
        self.marked = items
            .iter()
            .enumerate()
            .filter(|(_, it)| marked.contains(&it.value))
            .map(|(i, _)| i)
            .collect();
        self.items = items;
        self.refilter();
        if let Some(value) = chosen
            && let Some(at) = self
                .shown
                .iter()
                .position(|(i, _)| self.items[*i].value == value)
        {
            self.cursor = at;
            if self.cursor >= self.top + self.room.max(1) {
                self.top = self.cursor + 1 - self.room.max(1);
            }
        }
    }

    /// Its title given anew while it is up.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// Each item's text whole, by its place in the items given, shown in
    /// the lower part of the box for the row chosen.
    pub fn previews(mut self, previews: Vec<String>) -> Picker {
        self.previews = previews;
        self
    }

    /// `previews` beside the rows, in a box of 85% of the screen's width
    /// and 80% of its height, the rows taking 55% of it.
    pub fn beside(mut self, previews: Vec<String>) -> Picker {
        self.previews = previews;
        self.beside = true;
        self
    }

    /// The share of the screen its box takes.
    fn share(&self) -> (u16, u16) {
        if self.beside { (85, 80) } else { (60, 60) }
    }

    /// Drawn with UX 2.0's atoms (crates/ui/src/kit.rs), as board 15 draws the
    /// palette: what is typed in the input atom, the count matched at its
    /// right and a rule under it, and the chosen row's preview after a
    /// blank line, its first line bold and the rest dim, as tall as the
    /// longest preview needs. `caps`: the terminal draws the half circles.
    pub fn kit(mut self, caps: bool) -> Picker {
        self.kit = Some(caps);
        self
    }

    /// Rows marked with Tab and taken together with Enter, as fzf's
    /// `--multi` (`Outcome::PickedMany`).
    pub fn multi(mut self) -> Picker {
        self.multi = true;
        self
    }

    /// The chosen row marked, or unmarked when it was, and the cursor moved
    /// on toward `down` or up.
    fn mark(&mut self, down: bool) -> Step {
        let Some((i, _)) = self
            .shown
            .get(self.cursor)
            .filter(|_| self.takes(self.cursor))
        else {
            return Step::Same;
        };
        match self.marked.iter().position(|m| m == i) {
            Some(at) => {
                self.marked.remove(at);
            }
            None => self.marked.push(*i),
        }
        let to = if down {
            self.cursor + 1
        } else {
            self.cursor.saturating_sub(1)
        };
        self.move_to(to);
        Step::Redraw
    }

    /// Only each row's text matched, its tags and key shown but not
    /// matched, as fzf's `--nth=1` matched a branch's name and not its date.
    pub fn text_only(mut self) -> Picker {
        self.text_only = true;
        self.refilter();
        self
    }

    /// A line said under the count, dimmed, as fzf's `--header`.
    pub fn header(mut self, line: impl Into<String>) -> Picker {
        self.header.push(line.into());
        self
    }

    /// The box's line the first row is drawn on: after the prompt, the
    /// count and the header.
    fn first_row(&self) -> usize {
        2 + self.header.len()
    }

    /// Typed, as if by hand.
    pub fn query(mut self, query: &str) -> Picker {
        self.query = query.to_string();
        self.field = Field::new().with_text(query);
        self.refilter();
        self
    }

    /// What is typed now.
    pub fn typed(&self) -> &str {
        &self.query
    }

    /// The rows shown, in order, by their text.
    pub fn shown(&self) -> Vec<&str> {
        self.shown
            .iter()
            .map(|(i, _)| self.items[*i].text.as_str())
            .collect()
    }

    /// The row chosen, by its text; none when every row shown is off.
    pub fn chosen(&self) -> Option<&PickItem> {
        self.shown
            .get(self.cursor)
            .map(|(i, _)| &self.items[*i])
            .filter(|item| !item.off)
    }

    /// Whether the row shown at `row` can be taken.
    fn takes(&self, row: usize) -> bool {
        self.shown
            .get(row)
            .is_some_and(|(i, _)| !self.items[*i].off)
    }

    /// The row to stop on moving to `to`: the nearest that can be taken
    /// onward (down or up), else `to` itself, so the keys still reach the
    /// rows that are off past the last that can be taken, which Enter then
    /// leaves alone. None when no row is shown.
    fn on_row(&self, to: usize, down: bool) -> Option<usize> {
        let len = self.shown.len();
        if to >= len {
            return None;
        }
        let onward = if down {
            (to..len).find(|r| self.takes(*r))
        } else {
            (0..=to).rev().find(|r| self.takes(*r))
        };
        Some(onward.unwrap_or(to))
    }

    fn refilter(&mut self) {
        let kind = if self.exact {
            AtomKind::Substring
        } else {
            AtomKind::Fuzzy
        };
        let pattern = Pattern::new(&self.query, CaseMatching::Smart, Normalization::Smart, kind);
        let mut buf = Vec::new();
        let mut found: Vec<(usize, u32, Vec<u32>)> = Vec::new();
        let total = self.total();
        for (i, item) in self.items.iter().enumerate().take(total) {
            // The text comes first in the haystack, so the letters matched
            // in the text alone are where they would be in the whole.
            let hay = if self.text_only {
                item.text.clone()
            } else {
                item.haystack()
            };
            let mut indices = Vec::new();
            if let Some(score) = pattern.indices(
                Utf32Str::new(&hay, &mut buf),
                &mut self.matcher,
                &mut indices,
            ) {
                indices.sort_unstable();
                indices.dedup();
                found.push((i, score, indices));
            }
        }
        let mut matched: Vec<usize> = found.iter().map(|(i, _, _)| *i).collect();
        if self.kept {
            let words: Vec<String> = self
                .query
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            let written = |i: &usize| {
                let item = &self.items[*i];
                let hay = if self.text_only {
                    item.text.to_lowercase()
                } else {
                    item.haystack().to_lowercase()
                };
                words.iter().all(|w| hay.contains(w.as_str()))
            };
            // Stable, so each half stays in the list's order.
            matched.sort_by_cached_key(|i| !written(i));
        }
        let order: Vec<usize> = match &self.order {
            Some(order) => order(&self.query, &matched),
            None if self.kept => matched,
            None => {
                let mut by_score: Vec<_> = found.iter().map(|(i, s, _)| (*i, *s)).collect();
                by_score.sort_by_key(|(i, s)| (std::cmp::Reverse(*s), *i));
                by_score.into_iter().map(|(i, _)| i).collect()
            }
        };
        // By the item, so a long list (a repository's files) is shown in
        // one pass rather than searched for each row.
        let mut by_item: std::collections::HashMap<usize, Vec<u32>> =
            found.into_iter().map(|(i, _, idx)| (i, idx)).collect();
        self.shown = order
            .into_iter()
            .filter_map(|i| by_item.remove(&i).map(|idx| (i, idx)))
            .collect();
        self.cursor = self.on_row(0, true).unwrap_or(0);
        self.top = 0;
        if self.cursor >= self.room.max(1) {
            self.top = self.cursor + 1 - self.room.max(1);
        }
        self.hover = None;
    }

    fn pick(&self) -> Step {
        if !self.marked.is_empty() {
            let mut marked = self.marked.clone();
            marked.sort_unstable();
            return Step::Close(Outcome::PickedMany(
                marked
                    .into_iter()
                    .map(|i| Picked {
                        index: i,
                        value: self.items[i].value.clone(),
                        query: self.query.clone(),
                    })
                    .collect(),
            ));
        }
        match self.shown.get(self.cursor) {
            Some((i, _)) if self.items[*i].off => Step::Same,
            Some((i, _)) => Step::Close(Outcome::Picked(Picked {
                index: *i,
                value: self.items[*i].value.clone(),
                query: self.query.clone(),
            })),
            None if self.free => self.take_typed(),
            None => Step::Close(Outcome::Dismissed),
        }
    }

    /// Ctrl-O: the row, or what is typed in a free list with no row
    /// matching it, taken for the second thing.
    fn pick_also(&self) -> Step {
        match self.pick() {
            Step::Close(Outcome::Picked(p)) => Step::Close(Outcome::PickedAlso(p)),
            other => other,
        }
    }

    /// What is typed, picked as it is; nothing typed closes the list.
    fn take_typed(&self) -> Step {
        if self.query.trim().is_empty() {
            return Step::Close(Outcome::Dismissed);
        }
        Step::Close(Outcome::Picked(Picked {
            index: TYPED,
            value: self.query.clone(),
            query: self.query.clone(),
        }))
    }

    /// One row down or up, Down on the last row going to the first and Up
    /// on the first to the last (`menu::wrap_step`), passing over the rows
    /// that are off the way it moves.
    fn step(&mut self, down: bool) -> Step {
        let len = self.shown.len();
        let mut to = super::menu::wrap_step(self.cursor, len, down);
        // Headings are passed over the whole way round.
        let mut passed = 0;
        while self.headings && passed < len && !self.takes(to) {
            to = super::menu::wrap_step(to, len, down);
            passed += 1;
        }
        self.move_toward(to, down)
    }

    fn move_to(&mut self, to: usize) -> Step {
        self.move_toward(to, to > self.cursor)
    }

    fn move_toward(&mut self, to: usize, down: bool) -> Step {
        let to = to.min(self.shown.len().saturating_sub(1));
        // Already at the end it moves toward (PageUp on the first row,
        // PageDown on the last), it stays, rather than looking the other
        // way.
        if to == self.cursor {
            return Step::Same;
        }
        let Some(mut to) = self.on_row(to, down) else {
            return Step::Same;
        };
        // Only headings left that way (PageUp into the one at the top): the
        // nearest row past them that can be taken.
        if self.headings && !self.takes(to) {
            match self.on_row(to, !down) {
                Some(back) if self.takes(back) => to = back,
                _ => return Step::Same,
            }
        }
        if to == self.cursor {
            return Step::Same;
        }
        self.cursor = to;
        if self.cursor < self.top {
            self.top = self.cursor;
            // A heading stays in view above the row under it.
            while self.headings && self.top > 0 && !self.takes(self.top - 1) {
                self.top -= 1;
            }
        } else if self.cursor >= self.top + self.room.max(1) {
            self.top = self.cursor + 1 - self.room.max(1);
        }
        Step::Redraw
    }

    /// What is typed changed or its cursor moved: the rows shown follow it.
    fn edited(&mut self) -> Step {
        if self.field.text() == self.query {
            return Step::Redraw;
        }
        self.query = self.field.text().to_string();
        self.refilter();
        Step::Redraw
    }

    /// The columns the query gets on its line without the kit, after the
    /// prompt.
    fn plain_room(&self, inner: usize) -> usize {
        inner.saturating_sub(2 + draw::width(&self.prompt))
    }

    /// The columns a row's parts get in a box `inner` wide: the text, the
    /// tags and the key, with a space between each. The tags give way first
    /// when the box is narrow.
    fn columns(&self, inner: usize) -> (usize, usize, usize) {
        let key_w = self
            .items
            .iter()
            .map(|i| draw::width(&i.key))
            .max()
            .unwrap_or(0)
            .min(KEY_MAX);
        let mut tags_w = self
            .items
            .iter()
            .map(|i| draw::width(&i.tags))
            .max()
            .unwrap_or(0)
            .min(TAGS_MAX);
        let whole = tags_w;
        // The pointer's three columns, a space before the tags and the key,
        // and one at the right edge.
        let fixed = |tags_w: usize| {
            3 + usize::from(tags_w > 0) + tags_w + usize::from(key_w > 0) + key_w + 1
        };
        while tags_w > 0 && inner.saturating_sub(fixed(tags_w)) < TEXT_MIN {
            tags_w -= 1;
        }
        // Tags too narrow to read a word of are left out, but with
        // `short_tags` those that are short and whole.
        let least = if self.short_tags { whole.min(6) } else { 6 };
        if tags_w < least {
            tags_w = 0;
        }
        (inner.saturating_sub(fixed(tags_w)), tags_w, key_w)
    }

    fn row_line(&self, row: usize, widths: (usize, usize, usize), look: &Look) -> BoxLine {
        let (i, matched) = &self.shown[row];
        let item = &self.items[*i];
        let chosen = row == self.cursor;
        let (text_w, tags_w, key_w) = widths;
        // A heading with the kit: its label atom, the count at the right.
        if self.headings && item.off && self.kit.is_some() {
            if item.text.is_empty() {
                return BoxLine::blank();
            }
            let cols = 3
                + text_w
                + usize::from(tags_w > 0) * (1 + tags_w)
                + usize::from(key_w > 0) * (1 + key_w)
                + 1;
            return BoxLine::spans(kit::label(
                &item.text,
                Tone::Dim,
                item.key.parse().ok(),
                cols,
                &look.theme,
            ));
        }
        let fill = if chosen {
            Some(look.theme.highlight)
        } else if self.hover == Some(row) {
            Some(look.theme.panel)
        } else {
            None
        };
        let base = if item.off {
            look.faint()
        } else if chosen {
            look.bold_bright()
        } else {
            look.text()
        };
        let hit = Style::new().fg(draw::EDGE);
        let hit = if chosen {
            hit.add_modifier(Modifier::BOLD)
        } else {
            hit
        };
        // A row marked shows a + before it, as fzf's marker.
        let mark = if self.marked.contains(i) {
            Span::styled(
                "+",
                Style::new().fg(draw::EDGE).add_modifier(Modifier::BOLD),
            )
        } else {
            Span::raw(" ")
        };
        let mut spans: Vec<Span<'static>> = if chosen {
            vec![mark, look.pointer(), Span::raw(" ")]
        } else {
            vec![mark, Span::raw("  ")]
        };
        // Each part cut to its column, its matched letters lit; the
        // haystack's graphemes run text, space, tags, space, key.
        let tags_at = item.text.graphemes(true).count() as u32 + 1;
        let key_at = tags_at + item.tags.graphemes(true).count() as u32 + 1;
        spans.extend(lit(&item.text, text_w, base, hit, matched, 0));
        if tags_w > 0 {
            spans.push(Span::raw(" "));
            spans.extend(lit(&item.tags, tags_w, look.faint(), hit, matched, tags_at));
        }
        if key_w > 0 {
            spans.push(Span::raw(" "));
            spans.extend(lit(&item.key, key_w, look.dim(), hit, matched, key_at));
        }
        let line = BoxLine::spans(spans).fill(fill);
        if item.off { line } else { line.clickable() }
    }
}

/// A preview wrapped to the box, each line indented as written and a
/// column in, with whether it comes from the preview's first line.
fn preview_lines(whole: &str, inner: usize) -> Vec<(String, bool)> {
    whole
        .lines()
        .enumerate()
        .flat_map(|(n, l)| {
            let indent = l.len() - l.trim_start().len();
            let pad = " ".repeat(indent + 1);
            draw::wrap(l.trim_start(), inner.saturating_sub(indent + 2))
                .into_iter()
                .map(move |w| (format!("{pad}{w}"), n == 0))
        })
        .collect()
}

/// A part of a row cut and padded to its column, the graphemes matched (by
/// their place in the haystack, the part starting at `at`) in `hit`'s style
/// and the rest in `style`.
fn lit(
    text: &str,
    cols: usize,
    style: Style,
    hit: Style,
    matched: &[u32],
    at: u32,
) -> Vec<Span<'static>> {
    let whole = text.graphemes(true).count();
    let mut spans = Vec::new();
    let mut run = String::new();
    let mut run_lit = false;
    for (i, g) in draw::fit(text, cols).graphemes(true).enumerate() {
        let on = i < whole && matched.binary_search(&(at + i as u32)).is_ok();
        if on != run_lit && !run.is_empty() {
            spans.push(Span::styled(
                std::mem::take(&mut run),
                if run_lit { hit } else { style },
            ));
        }
        run_lit = on;
        run.push_str(g);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, if run_lit { hit } else { style }));
    }
    spans
}

impl Picker {
    /// The chosen row's preview beside the rows, `list_w` columns in, a
    /// faint line between them.
    fn draw_beside(&self, buf: &mut Buffer, drawn: &Drawn, list_w: usize, look: &Look) {
        let first = drawn.inner.y + self.first_row() as u16;
        let at = Rect::new(
            drawn.inner.x + list_w as u16 + 1,
            first,
            drawn.inner.width.saturating_sub(list_w as u16 + 2),
            drawn.inner.bottom().saturating_sub(first + 2),
        );
        if at.width <= 10 {
            return;
        }
        for y in at.top()..at.bottom() {
            buf[(at.x - 1, y)].set_symbol("│").set_style(look.faint());
            for x in at.left()..at.right() {
                buf[(x, y)].reset();
            }
        }
        let whole = self
            .shown
            .get(self.cursor)
            .and_then(|(i, _)| self.previews.get(*i))
            .map(String::as_str)
            .unwrap_or("");
        let rows = whole
            .lines()
            .flat_map(|l| draw::wrap(l, at.width as usize))
            .take(at.height as usize);
        for (y, row) in (at.y..).zip(rows) {
            draw::put_line(buf, at.x, y, at.width, &Line::styled(row, look.text()));
        }
    }
}

impl Overlay for Picker {
    fn kept(&self) -> Option<crate::overlay::Kept> {
        Some(crate::overlay::Kept {
            typed: self.query.clone(),
            chosen: self.chosen().map(|item| item.value.clone()),
        })
    }

    fn restore(&mut self, kept: &crate::overlay::Kept) {
        self.query = kept.typed.clone();
        self.field = Field::new().with_text(&kept.typed);
        self.refilter();
        if let Some(at) = kept.chosen.as_ref().and_then(|value| {
            self.shown
                .iter()
                .position(|(i, _)| self.items[*i].value == *value)
        }) {
            self.cursor = at;
            if self.cursor >= self.top + self.room.max(1) {
                self.top = self.cursor + 1 - self.room.max(1);
            }
        }
    }

    fn drawn(&self) -> Option<&crate::draw::Drawn> {
        self.drawn.as_ref()
    }

    fn kind(&self) -> &'static str {
        self.kind
    }

    fn stands_out(&self) -> Option<ratatui::layout::Rect> {
        self.drawn.as_ref().map(|d| d.outer)
    }

    fn described(&self) -> Option<Described> {
        let last = self.shown.len().saturating_sub(describe::MOST_ROWS);
        let first = self.cursor.saturating_sub(describe::MOST_ROWS / 2);
        let first = first.min(last);
        let rows = self.shown.iter().skip(first).take(describe::MOST_ROWS);
        let rows = rows.map(|(i, matched)| {
            let item = &self.items[*i];
            // The letters matched are counted in graphemes.
            let mut matches = Vec::new();
            let mut at = 0;
            for (n, letter) in item.text.graphemes(true).enumerate() {
                let next = at + letter.chars().count() as u32;
                if matched.binary_search(&(n as u32)).is_ok() {
                    matches.extend(at..next);
                }
                at = next;
            }
            describe::ListRow {
                text: item.text.clone(),
                matches,
                tags: item.tags.clone(),
                key: item.key.clone(),
                off: item.off,
                heading: item.off && self.headings,
                marked: self.marked.contains(i),
            }
        });
        let mut keys = Vec::new();
        if let Some((enter, other)) = &self.also {
            keys.extend([Fact::new("↵", enter), Fact::new("ctrl-o", other)]);
        }
        if self.free {
            keys.push(Fact::new("alt-↵", "take what's typed"));
        }
        if self.multi {
            keys.push(Fact::new("tab", "mark"));
        }
        let chosen = self.shown.get(self.cursor);
        let preview = chosen.and_then(|(i, _)| self.previews.get(*i));
        Some(Described::List(describe::List {
            title: self.title.clone(),
            prompt: self.prompt.clone(),
            typed: describe::Typed::of(&self.field),
            header: self.header.clone(),
            matched: self.shown.len(),
            of: self.total(),
            first,
            rows: rows.collect(),
            chosen: self.cursor,
            preview: preview.cloned().unwrap_or_default(),
            beside: self.beside,
            keys,
        }))
    }

    fn act(&mut self, act: Act) -> Step {
        match act {
            Act::Go(row) if row != self.cursor && self.takes(row) => {
                self.cursor = row;
                Step::Redraw
            }
            Act::Take(row) if self.takes(row) => {
                self.cursor = row;
                self.pick()
            }
            Act::Close => Step::Close(Outcome::Dismissed),
            _ => Step::Same,
        }
    }

    fn draw(&mut self, buf: &mut Buffer, look: &Look) {
        // The box's size first, for the room its rows have: the share of the
        // screen palette.sh's popup took, less the prompt, the count, and the
        // blank line and keys at the bottom.
        // As a pane beside a narrow lone pane, the columns there whole.
        let area = buf.area;
        let (cols_pct, rows_pct) = self.share();
        let (outer_w, outer_h) = match draw::pane_beside(area, look) {
            Some(pane) => (pane.width as usize, pane.height as usize),
            None => (
                (area.width as usize * cols_pct as usize / 100)
                    .max(40)
                    .min(area.width as usize),
                (area.height as usize * rows_pct as usize / 100)
                    .max(10)
                    .min(area.height as usize),
            ),
        };
        let inner = outer_w.saturating_sub(2);
        // Beside the previews the rows take 55% of the box.
        let list_w = if self.beside {
            (inner * 55 / 100).max(20)
        } else {
            inner
        };
        let rows = outer_h.saturating_sub(2 + self.first_row() + 2).max(1);
        // With previews, the lower half shows the chosen one, under a rule;
        // drawn with the kit, as many rows as the longest needs, at most
        // that half.
        let preview_rows = if self.previews.is_empty() || self.beside {
            0
        } else if self.kit.is_some() {
            let longest = self
                .previews
                .iter()
                .map(|p| preview_lines(p, inner).len())
                .max()
                .unwrap_or(0);
            (longest + 1).min(rows / 2)
        } else {
            rows / 2
        };
        self.room = rows.saturating_sub(preview_rows).max(1);
        if self.cursor >= self.top + self.room {
            self.top = self.cursor + 1 - self.room;
        }
        let widths = self.columns(list_w);
        let none_taken = !self.items.is_empty() && self.items.iter().all(|i| i.off);
        let total = self.total();
        let count = if none_taken {
            format!("{}/{total} (none can be picked)", self.shown.len())
        } else if self.marked.is_empty() {
            format!("{}/{total}", self.shown.len())
        } else {
            format!(
                "{}/{total} ({} marked)",
                self.shown.len(),
                self.marked.len()
            )
        };
        self.field_at = match self.kit {
            Some(_) => (kit::input_field_room("", inner, draw::width(&count)), 3),
            None => (self.plain_room(inner), 1 + draw::width(&self.prompt)),
        };
        let mut lines = match self.kit {
            Some(caps) => vec![
                BoxLine::spans(kit::input_field(
                    "",
                    &self.field,
                    "",
                    inner,
                    vec![Span::styled(count, Tone::Dim.style(&look.theme))],
                    &look.theme,
                    caps,
                    true,
                )),
                BoxLine::spans(vec![kit::rule(inner, &look.theme)]),
            ],
            None => vec![
                BoxLine::spans(
                    [Span::styled(
                        format!(" {}", self.prompt),
                        Style::new().fg(draw::EDGE),
                    )]
                    .into_iter()
                    .chain(
                        self.field
                            .one_row(self.plain_room(inner), look.bright(), look.dim()),
                    )
                    .collect(),
                ),
                BoxLine::text(format!("   {count}"), look.dim()),
            ],
        };
        for line in &self.header {
            lines.push(BoxLine::text(format!("   {line}"), look.dim()));
        }
        for row in self.top..(self.top + self.room).min(self.shown.len()) {
            lines.push(self.row_line(row, widths, look));
        }
        if preview_rows > 1 {
            while lines.len() < self.first_row() + self.room {
                lines.push(BoxLine::blank());
            }
            lines.push(match self.kit {
                Some(_) => BoxLine::blank(),
                None => BoxLine::text("─".repeat(inner), look.faint()),
            });
            let whole = self
                .shown
                .get(self.cursor)
                .and_then(|(i, _)| self.previews.get(*i))
                .map(String::as_str)
                .unwrap_or("");
            let mut shown = preview_lines(whole, inner);
            let room = preview_rows - 1;
            // Drawn with the kit, a preview too long for its room keeps its
            // last line whole, however it wraps (the palette's key), and
            // ends what it cuts with `…`.
            let last_rows = match whole.lines().count() {
                0 | 1 => 0,
                _ => preview_lines(whole.lines().last().unwrap_or(""), inner).len(),
            };
            if self.kit.is_some() && shown.len() > room && room > last_rows && last_rows > 0 {
                let last = shown.split_off(shown.len() - last_rows);
                shown.truncate(room - last_rows);
                if let Some((cut, _)) = shown.last_mut() {
                    *cut = draw::fit(&format!("{cut}…"), inner).trim_end().to_string();
                }
                shown.extend(last.into_iter().map(|(l, _)| (l, false)));
            }
            for (line, first) in shown.into_iter().take(room) {
                let style = match self.kit {
                    Some(_) if first => Tone::Text.bold(&look.theme),
                    Some(_) => Tone::Dim.style(&look.theme),
                    None => look.text(),
                };
                lines.push(BoxLine::text(line, style));
            }
        }
        let keys = match &self.also {
            Some((enter, other)) => {
                format!("↑↓ move  ↵ {enter}  ctrl-o {other}  esc close")
            }
            None if self.free => {
                "type to filter  ↑↓ move  ↵ choose  alt-↵ take what's typed  esc close".into()
            }
            None if self.multi => {
                "type to filter  ↑↓ move  tab mark  ↵ choose the marked  esc close".into()
            }
            None => "type to filter  ↑↓ move  ↵ choose  esc close".into(),
        };
        let mut spec = BoxSpec::new(&self.title, &lines);
        spec.keys = Some(&keys);
        spec.place = Place::Share { cols_pct, rows_pct };
        // fzf's lists kept Esc alone, with no close button of their own.
        spec.closes = false;
        let drawn = draw::draw_box(buf, &spec, look);
        if self.beside {
            self.draw_beside(buf, &drawn, list_w, look);
        }
        draw::edge_bar(
            buf,
            &drawn,
            (self.first_row(), self.room),
            (self.shown.len(), self.top),
            look,
        );
        self.drawn = Some(drawn);
    }

    fn key(&mut self, key: Key, _look: &Look) -> Step {
        let ctrl = key.mods == Mods::CTRL;
        match key.code {
            KeyCode::Enter if self.free && key.mods == Mods::ALT => self.take_typed(),
            KeyCode::Enter if key.mods == Mods::NONE => self.pick(),
            KeyCode::Char('o') if ctrl && self.also.is_some() => self.pick_also(),
            KeyCode::Esc => Step::Close(Outcome::Dismissed),
            KeyCode::Char('c' | 'g') if ctrl => Step::Close(Outcome::Dismissed),
            KeyCode::Tab if self.multi => self.mark(true),
            KeyCode::BackTab if self.multi => self.mark(false),
            _ if let Some(by) = crate::kit::nav::typing_rows(key) => self.step(by > 0),
            // C-k is the field's, to the line's end.
            KeyCode::Char('j') if ctrl => self.step(true),
            KeyCode::Tab => self.move_to(self.cursor + 1),
            KeyCode::BackTab => self.move_to(self.cursor.saturating_sub(1)),
            KeyCode::PageDown => self.move_to(self.cursor + self.room),
            KeyCode::PageUp => self.move_to(self.cursor.saturating_sub(self.room)),
            _ => match self.field.key(key) {
                Edit::Changed | Edit::Moved => self.edited(),
                _ => Step::Same,
            },
        }
    }

    fn paste(&mut self, text: &str, _look: &Look) -> Step {
        self.field.paste(text);
        self.edited()
    }

    fn mouse(&mut self, mouse: Mouse, _look: &Look) -> Step {
        // Its scroll bar: a press pages toward it, a drag moves the list,
        // the cursor kept on a row shown.
        let bar = self
            .drawn
            .as_ref()
            .and_then(|d| match self.dragging {
                Some(_) => draw::edge_bar_drag_row(d, self.first_row(), mouse.row),
                None => draw::edge_bar_row(d, (self.first_row(), self.room), mouse.col, mouse.row),
            })
            .filter(|_| self.shown.len() > self.room);
        let (total, room) = (self.shown.len(), self.room);
        let to = match (mouse.kind, mouse.button, bar) {
            (MouseKind::Press, MouseButton::Left, Some(row)) => {
                self.dragging = Some(kit::scroll_grab(total, self.top, room, room, row));
                Some(kit::scroll_press(total, self.top, room, room, row).unwrap_or(self.top))
            }
            (MouseKind::Drag, _, Some(row)) if self.dragging.is_some() => {
                let grab = self.dragging.unwrap_or_default();
                Some(kit::scroll_drag(total, room, room, row, grab))
            }
            (MouseKind::Drag, ..) if self.dragging.is_some() => return Step::Same,
            (MouseKind::Release, ..) if self.dragging.is_some() => {
                self.dragging = None;
                return Step::Same;
            }
            _ => None,
        };
        if let Some(to) = to {
            self.top = to;
            let kept = self.cursor.clamp(to, to + room - 1).min(total - 1);
            // Kept on a row shown that can be taken, else on the off row,
            // which Enter leaves alone.
            self.cursor = (to..(to + room).min(total))
                .filter(|r| self.takes(*r))
                .min_by_key(|r| r.abs_diff(kept))
                .unwrap_or(kept);
            return Step::Redraw;
        }
        let Some(drawn) = &self.drawn else {
            return Step::Same;
        };
        let hit = drawn.hit(mouse.col, mouse.row);
        let first = self.first_row();
        // A row that can't be taken neither lights nor takes a click.
        // A click in what is typed puts the cursor there.
        if let (Hit::Line(0, col), Gesture::Click) = (hit, draw::gesture(&mouse)) {
            let (room, start) = self.field_at;
            self.field
                .click_one_row(room, (col as usize).saturating_sub(start));
            return Step::Redraw;
        }
        let row = match hit {
            Hit::Line(i, _) if i >= first && i < first + self.room => {
                Some(self.top + i - first).filter(|r| self.takes(*r))
            }
            _ => None,
        };
        match draw::gesture(&mouse) {
            Gesture::Click => {
                if hit == Hit::Outside {
                    return Step::Close(Outcome::Dismissed);
                }
                let Some(row) = row else {
                    return Step::Same;
                };
                let now = Instant::now();
                let again = self
                    .last_click
                    .is_some_and(|(at, r)| r == row && now.duration_since(at) < DOUBLE_CLICK);
                self.last_click = Some((now, row));
                self.cursor = row;
                if again { self.pick() } else { Step::Redraw }
            }
            Gesture::WheelDown => self.move_to(self.cursor + 1),
            Gesture::WheelUp => self.move_to(self.cursor.saturating_sub(1)),
            Gesture::Move => {
                if row == self.hover {
                    Step::Same
                } else {
                    self.hover = row;
                    Step::Redraw
                }
            }
            _ => Step::Same,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::screen;
    use crate::input::{MouseButton, MouseKind};
    use ratatui::layout::Rect;

    fn items() -> Vec<PickItem> {
        [
            "Split pane to the left",
            "Close the pane",
            "New tab",
            "Zoom the pane in or out",
        ]
        .iter()
        .enumerate()
        .map(|(i, t)| PickItem::new(*t, i.to_string()))
        .collect()
    }

    fn typed(p: &mut Picker, text: &str) {
        for c in text.chars() {
            p.key(Key::new(KeyCode::Char(c), Mods::NONE), &Look::default());
        }
    }

    #[test]
    fn a_list_opened_again_takes_what_was_typed_and_the_row_chosen_by_its_value() {
        let mut first = Picker::new("t", items());
        typed(&mut first, "pane");
        first.key(Key::new(KeyCode::Down, Mods::NONE), &Look::default());
        let kept = first.kept().unwrap();
        assert_eq!(kept.typed, "pane");
        // The same rows in another order, as the palette's recent first.
        let mut again = Picker::new("t", items().into_iter().rev().collect());
        again.restore(&kept);
        assert_eq!(again.typed(), "pane");
        assert_eq!(again.chosen().map(|i| &i.value), kept.chosen.as_ref());
    }

    #[test]
    fn a_short_tag_that_fits_whole_is_drawn_and_one_cut_short_is_left_out() {
        let tagged = |tag: &str| {
            let mut items = items();
            items[1].tags = tag.into();
            Picker::new("Pick", items)
        };
        assert_eq!(tagged("now").columns(60).1, 0, "left out unless asked for");
        assert_eq!(tagged("now").short_tags().columns(60).1, 3);
        assert_eq!(tagged("#tabs #panes").short_tags().columns(60).1, 12);
        // No room for the text and six columns of a longer tag: none.
        let narrow = 3 + 1 + 5 + 1 + TEXT_MIN;
        assert_eq!(tagged("#tabs #panes").short_tags().columns(narrow).1, 0);
    }

    #[test]
    fn rows_searched_from_show_only_once_something_is_typed() {
        let mut p = Picker::new("Pick", items()).keep_order().searched_from(2);
        assert_eq!(p.shown(), ["Split pane to the left", "Close the pane"]);
        typed(&mut p, "pane");
        assert_eq!(
            p.shown(),
            [
                "Split pane to the left",
                "Close the pane",
                "Zoom the pane in or out"
            ],
            "the rows to search found by typing, after the rest"
        );
    }

    #[test]
    fn it_opens_on_the_row_it_is_started_on_and_typing_goes_back_to_the_first() {
        let mut p = Picker::new("Pick", items()).start_on(2);
        assert_eq!(p.chosen().map(|i| i.text.as_str()), Some("New tab"));
        typed(&mut p, "pane");
        assert_eq!(p.cursor, 0);
        // An item that is off, or past the list, leaves it on the first row.
        let mut off = items();
        off[2].off = true;
        let p = Picker::new("Pick", off).start_on(2);
        assert_eq!(p.cursor, 0);
        let p = Picker::new("Pick", items()).start_on(9);
        assert_eq!(p.cursor, 0);
    }

    #[test]
    fn the_query_edits_as_a_field_and_s_enter_picks_nothing() {
        let look = Look::default();
        let mut p = Picker::new("Pick", items());
        typed(&mut p, "new tab");
        p.key(Key::new(KeyCode::Home, Mods::NONE), &look);
        p.key(Key::new(KeyCode::Right, Mods::ALT), &look);
        p.key(Key::new(KeyCode::Char('k'), Mods::CTRL), &look);
        assert_eq!(p.typed(), "new");
        assert_eq!(
            p.key(Key::new(KeyCode::Enter, Mods::SHIFT), &look),
            Step::Same
        );
    }

    #[test]
    fn typing_filters_fuzzily_and_enter_picks() {
        let mut p = Picker::new("Pick", items());
        assert_eq!(p.shown().len(), 4);
        typed(&mut p, "nwtb");
        assert_eq!(p.shown(), vec!["New tab"]);
        assert_eq!(
            p.key(Key::new(KeyCode::Enter, Mods::NONE), &Look::default()),
            Step::Close(Outcome::Picked(Picked {
                index: 2,
                value: "2".into(),
                query: "nwtb".into(),
            }))
        );
    }

    #[test]
    fn up_on_the_first_row_chooses_the_last_and_down_on_the_last_the_first() {
        let look = Look::default();
        let mut p = Picker::new("Pick", items());
        assert_eq!(p.key(Key::plain(KeyCode::Up), &look), Step::Redraw);
        assert_eq!(p.chosen().unwrap().text, "Zoom the pane in or out");
        // PageDown on the last row stays there.
        assert_eq!(p.key(Key::plain(KeyCode::PageDown), &look), Step::Same);
        p.key(Key::plain(KeyCode::Down), &look);
        assert_eq!(p.chosen().unwrap().text, "Split pane to the left");
        p.key(Key::new(KeyCode::Char('p'), Mods::CTRL), &look);
        assert_eq!(p.chosen().unwrap().text, "Zoom the pane in or out");
        p.key(Key::new(KeyCode::Char('n'), Mods::CTRL), &look);
        assert_eq!(p.chosen().unwrap().text, "Split pane to the left");

        // Filtered, it wraps over the rows that match.
        typed(&mut p, "pane");
        let shown = p.shown();
        assert_eq!(shown.len(), 3);
        let (first, last) = (shown[0].to_string(), shown[2].to_string());
        p.key(Key::plain(KeyCode::Up), &look);
        assert_eq!(p.chosen().unwrap().text, last);
        p.key(Key::plain(KeyCode::Down), &look);
        assert_eq!(p.chosen().unwrap().text, first);
    }

    #[test]
    fn a_free_list_takes_what_is_typed_when_no_row_matches_or_on_alt_enter() {
        let enter = |p: &mut Picker, mods| p.key(Key::new(KeyCode::Enter, mods), &Look::default());
        let mut p = Picker::new("Pick", items()).exact().free();
        typed(&mut p, "~/elsewhere");
        assert!(p.shown().is_empty());
        assert_eq!(
            enter(&mut p, Mods::NONE),
            Step::Close(Outcome::Picked(Picked {
                index: TYPED,
                value: "~/elsewhere".into(),
                query: "~/elsewhere".into(),
            }))
        );
        let mut p = Picker::new("Pick", items()).exact().free();
        typed(&mut p, "pane");
        assert!(matches!(
            enter(&mut p, Mods::ALT),
            Step::Close(Outcome::Picked(Picked { index: TYPED, .. }))
        ));
        let mut empty = Picker::new("Pick", Vec::new()).free();
        assert_eq!(
            enter(&mut empty, Mods::NONE),
            Step::Close(Outcome::Dismissed),
            "nothing typed is nothing taken"
        );
        let mut strict = Picker::new("Pick", items());
        typed(&mut strict, "zzzz");
        assert_eq!(
            enter(&mut strict, Mods::NONE),
            Step::Close(Outcome::Dismissed)
        );
    }

    #[test]
    fn a_list_that_does_two_things_takes_the_second_on_ctrl_o_and_names_both() {
        let ctrl_o = Key::new(KeyCode::Char('o'), Mods::CTRL);
        let mut plain = Picker::new("Pick", items());
        assert_eq!(plain.key(ctrl_o, &Look::default()), Step::Same);
        let mut p = Picker::new("Links", items()).also("read it", "open in browser");
        typed(&mut p, "new");
        assert_eq!(
            p.key(ctrl_o, &Look::default()),
            Step::Close(Outcome::PickedAlso(Picked {
                index: 2,
                value: "2".into(),
                query: "new".into(),
            }))
        );
        let mut buf = Buffer::empty(Rect::new(0, 0, 160, 30));
        p.draw(&mut buf, &Look::default());
        let shown = screen(&buf);
        assert!(
            shown
                .iter()
                .any(|l| l.contains("↵ read it  ctrl-o open in browser")),
            "{shown:?}"
        );
    }

    #[test]
    fn a_list_that_keeps_its_order_shows_the_matches_as_they_were_given() {
        let rows = || {
            ["Put a new entry", "xpanex", "pane"]
                .iter()
                .map(|t| PickItem::new(*t, *t))
                .collect::<Vec<_>>()
        };
        let mut best = Picker::new("Pick", rows());
        typed(&mut best, "pane");
        assert_eq!(best.shown(), vec!["pane", "Put a new entry", "xpanex"]);
        let mut kept = Picker::new("Pick", rows()).keep_order();
        typed(&mut kept, "pane");
        // The rows holding the word as written, in the list's order, then
        // the one matched as scattered letters.
        assert_eq!(kept.shown(), vec!["xpanex", "pane", "Put a new entry"]);
    }

    #[test]
    fn exact_matches_words_as_written() {
        let mut p = Picker::new("Pick", items()).exact();
        typed(&mut p, "pane");
        assert_eq!(p.shown().len(), 3);
        p.key(Key::new(KeyCode::Char('u'), Mods::CTRL), &Look::default());
        typed(&mut p, "cpn");
        assert!(
            p.shown().is_empty(),
            "no scattered letters: {:?}",
            p.shown()
        );
        assert_eq!(
            p.key(Key::new(KeyCode::Enter, Mods::NONE), &Look::default()),
            Step::Close(Outcome::Dismissed)
        );
    }

    #[test]
    fn it_moves_and_draws_the_matched_letters() {
        let look = Look::default();
        let mut p = Picker::new("Actions", items()).prompt("action> ");
        p.key(Key::new(KeyCode::Down, Mods::NONE), &look);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(s.iter().any(|l| l.contains("action> ▏")), "{s:#?}");
        assert!(s.iter().any(|l| l.contains("4/4")));
        assert!(s.iter().any(|l| l.contains(" › Close the pane")));
        typed(&mut p, "zoom");
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        let y = s.iter().position(|l| l.contains("› Zoom")).unwrap() as u16;
        let x = s[y as usize].find("Zoom").unwrap() as u16;
        // The screen is ASCII up to there, so its bytes are its columns.
        let x = s[y as usize][..x as usize].chars().count() as u16;
        assert_eq!(buf[(x, y)].fg, draw::EDGE, "matched letters in colour81");
    }

    #[test]
    fn a_row_that_is_off_is_drawn_faint_passed_over_and_never_taken() {
        let look = Look::default();
        let enter = Key::new(KeyCode::Enter, Mods::NONE);
        let down = Key::new(KeyCode::Down, Mods::NONE);
        let mut rows = items();
        rows[0].off = true;
        rows[2].off = true;
        let mut p = Picker::new("Pick", rows.clone());
        assert_eq!(p.chosen().unwrap().text, "Close the pane", "not opened on");
        p.key(down, &look);
        assert_eq!(p.chosen().unwrap().text, "Zoom the pane in or out");
        p.key(Key::new(KeyCode::Up, Mods::NONE), &look);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
        // Past the last row that can be taken, the keys still move, onto
        // the rows that are off, and Enter there takes nothing.
        p.key(Key::new(KeyCode::Up, Mods::NONE), &look);
        assert!(p.chosen().is_none());
        assert_eq!(p.key(enter, &look), Step::Same);
        // Up on the first row wraps to the last that can be taken, and
        // Down there back to the first that can.
        p.key(Key::new(KeyCode::Up, Mods::NONE), &look);
        assert_eq!(p.chosen().unwrap().text, "Zoom the pane in or out");
        p.key(down, &look);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
        p.key(Key::new(KeyCode::Up, Mods::NONE), &look);
        assert!(p.chosen().is_none());
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        let y = s.iter().position(|l| l.contains("Split pane")).unwrap() as u16;
        let x = s[y as usize].find("Split").unwrap();
        let x = s[y as usize][..x].chars().count() as u16;
        assert_eq!(buf[(x, y)].fg, look.theme.faint, "{s:#?}");

        // Filtered to an off row alone, Enter takes nothing.
        typed(&mut p, "new tab");
        assert_eq!(p.shown(), vec!["New tab"]);
        assert!(p.chosen().is_none());
        assert_eq!(p.key(enter, &look), Step::Same);

        // Every row off, the count says so.
        for row in &mut rows {
            row.off = true;
        }
        let mut p = Picker::new("Pick", rows);
        assert_eq!(p.key(enter, &look), Step::Same);
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(
            s.iter().any(|l| l.contains("4/4 (none can be picked)")),
            "{s:#?}"
        );
    }

    #[test]
    fn rows_that_are_off_as_headings_are_never_stopped_on() {
        let look = Look::default();
        let mut rows = items();
        rows[0].off = true;
        rows[2].off = true;
        let mut p = Picker::new("Pick", rows).headings();
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
        // Up under the heading goes round to the last row, and Down there
        // comes back under it.
        p.key(Key::plain(KeyCode::Up), &look);
        assert_eq!(p.chosen().unwrap().text, "Zoom the pane in or out");
        p.key(Key::plain(KeyCode::Down), &look);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
        assert_eq!(p.key(Key::plain(KeyCode::PageUp), &look), Step::Same);
        assert_eq!(p.key(Key::plain(KeyCode::BackTab), &look), Step::Same);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
        // PageUp from lower down stops under the heading, not short of it.
        p.key(Key::plain(KeyCode::Up), &look);
        assert_eq!(p.chosen().unwrap().text, "Zoom the pane in or out");
        assert_eq!(p.key(Key::plain(KeyCode::PageUp), &look), Step::Redraw);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
    }

    #[test]
    fn with_the_kit_a_heading_is_its_label_with_its_count() {
        let look = Look::default();
        let rows = vec![
            PickItem {
                off: true,
                key: "41".into(),
                ..PickItem::new("Every note", "")
            },
            PickItem {
                key: "2h".into(),
                ..PickItem::new("Standup", "Standup.md")
            },
        ];
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        let mut p = Picker::new("Notes", rows.clone()).headings().kit(false);
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        let label = s
            .iter()
            .find(|l| l.contains("EVERY NOTE"))
            .expect("the label");
        assert!(
            label
                .trim_end()
                .trim_end_matches('│')
                .trim_end()
                .ends_with("41"),
            "{s:#?}"
        );
        // Without the kit, the heading is the row as written.
        let mut p = Picker::new("Notes", rows).headings();
        p.draw(&mut buf, &look);
        assert!(screen(&buf).iter().any(|l| l.contains("Every note")));
    }

    #[test]
    fn a_long_list_has_a_scroll_bar_on_its_edge_that_pages_and_drags() {
        let look = Look::default();
        let many = (0..60)
            .map(|i| PickItem::new(format!("Row {i}"), i.to_string()))
            .collect();
        let mut p = Picker::new("Pick", many);
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        p.draw(&mut buf, &look);
        let d = p.drawn.clone().unwrap();
        let x = d.outer.right() - 1;
        let first = p.first_row();
        let rows: Vec<u16> = d
            .rows
            .iter()
            .filter(|(_, i)| *i >= first && *i < first + p.room)
            .map(|(y, _)| *y)
            .collect();
        let edge: String = rows
            .iter()
            .map(|y| buf[(x, *y)].symbol().to_string())
            .collect();
        assert!(edge.starts_with('┃') && edge.ends_with('│'), "{edge}");
        let at = |kind, row| Mouse {
            kind,
            button: MouseButton::Left,
            col: x,
            row,
            mods: Mods::NONE,
        };
        assert_eq!(
            p.mouse(at(MouseKind::Press, *rows.last().unwrap()), &look),
            Step::Redraw
        );
        assert_eq!(p.top, p.room, "a page down");
        assert!(p.cursor >= p.top, "the cursor on a row shown");
        p.mouse(at(MouseKind::Drag, rows[0]), &look);
        assert_eq!(p.top, 0, "dragged to the top");
        p.mouse(at(MouseKind::Release, rows[0]), &look);
    }

    #[test]
    fn paging_by_the_scroll_bar_onto_rows_that_are_off_takes_nothing_hidden() {
        let look = Look::default();
        let many = (0..60)
            .map(|i| PickItem {
                off: i > 0,
                ..PickItem::new(format!("Row {i}"), i.to_string())
            })
            .collect();
        let mut p = Picker::new("Pick", many);
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        p.draw(&mut buf, &look);
        let d = p.drawn.clone().unwrap();
        let first = p.first_row();
        let last = d
            .rows
            .iter()
            .filter(|(_, i)| *i >= first && *i < first + p.room)
            .map(|(y, _)| *y)
            .max()
            .unwrap();
        let press = Mouse {
            kind: MouseKind::Press,
            button: MouseButton::Left,
            col: d.outer.right() - 1,
            row: last,
            mods: Mods::NONE,
        };
        p.mouse(press, &look);
        assert_eq!(p.top, p.room, "a page down, onto rows that are off");
        assert!(p.chosen().is_none());
        assert_eq!(
            p.key(Key::new(KeyCode::Enter, Mods::NONE), &look),
            Step::Same
        );

        // The keys reach them too, and come back to the row that can be
        // taken.
        let mut p = Picker::new("Pick", p.items.clone());
        p.draw(&mut buf, &look);
        p.key(Key::new(KeyCode::PageDown, Mods::NONE), &look);
        p.key(Key::new(KeyCode::PageDown, Mods::NONE), &look);
        assert!(p.top > 0, "paged down by the keys");
        assert!(p.chosen().is_none());
        p.key(Key::new(KeyCode::PageUp, Mods::NONE), &look);
        p.key(Key::new(KeyCode::PageUp, Mods::NONE), &look);
        assert_eq!(p.chosen().unwrap().text, "Row 0");
    }

    #[test]
    fn a_click_chooses_and_a_second_picks() {
        let look = Look::default();
        let mut p = Picker::new("Pick", items());
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        p.draw(&mut buf, &look);
        let d = p.drawn.clone().unwrap();
        let row = d.rows[3].0;
        let click = Mouse {
            kind: MouseKind::Press,
            button: MouseButton::Left,
            col: d.inner.x + 5,
            row,
            mods: Mods::NONE,
        };
        assert_eq!(p.mouse(click, &look), Step::Redraw);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
        assert!(matches!(
            p.mouse(click, &look),
            Step::Close(Outcome::Picked(_))
        ));
        let outside = Mouse {
            col: 0,
            row: 0,
            ..click
        };
        assert_eq!(p.mouse(outside, &look), Step::Close(Outcome::Dismissed));
    }

    #[test]
    fn tab_marks_rows_in_a_list_that_takes_several_and_enter_takes_them() {
        let look = Look::default();
        let tab = |p: &mut Picker, mods| p.key(Key::new(KeyCode::Tab, mods), &look);
        let mut p = Picker::new("Pick", items()).multi();
        tab(&mut p, Mods::NONE);
        p.key(Key::new(KeyCode::Down, Mods::NONE), &look);
        tab(&mut p, Mods::NONE);
        assert_eq!(p.chosen().unwrap().text, "Zoom the pane in or out");
        // Typing keeps the marks; Tab on a row marks it, and again unmarks
        // it.
        typed(&mut p, "zoom");
        tab(&mut p, Mods::NONE);
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        p.draw(&mut buf, &look);
        assert!(screen(&buf).iter().any(|l| l.contains("(3 marked)")));
        p.key(Key::new(KeyCode::Char('u'), Mods::CTRL), &look);
        p.key(Key::new(KeyCode::Down, Mods::NONE), &look);
        p.key(Key::new(KeyCode::Down, Mods::NONE), &look);
        p.key(Key::new(KeyCode::Down, Mods::NONE), &look);
        tab(&mut p, Mods::NONE);
        let Step::Close(Outcome::PickedMany(many)) =
            p.key(Key::new(KeyCode::Enter, Mods::NONE), &look)
        else {
            panic!("the marked rows taken");
        };
        assert_eq!(
            many.iter().map(|m| m.index).collect::<Vec<_>>(),
            vec![0, 2],
            "in the list's order"
        );
        // None marked: Enter takes the chosen row alone; a plain list's Tab
        // moves.
        let mut p = Picker::new("Pick", items()).multi();
        assert!(matches!(
            p.key(Key::new(KeyCode::Enter, Mods::NONE), &look),
            Step::Close(Outcome::Picked(_))
        ));
        let mut plain = Picker::new("Pick", items());
        tab(&mut plain, Mods::NONE);
        assert_eq!(plain.chosen().unwrap().text, "Close the pane");
    }

    #[test]
    fn a_list_matching_text_alone_leaves_the_tags_out() {
        let rows = vec![
            PickItem {
                text: "fix-login".into(),
                tags: "2 days ago".into(),
                value: "fix-login".into(),
                ..PickItem::default()
            },
            PickItem {
                text: "days-off".into(),
                tags: "3 weeks ago".into(),
                value: "days-off".into(),
                ..PickItem::default()
            },
        ];
        let mut p = Picker::new("Branches", rows.clone()).exact().text_only();
        typed(&mut p, "days");
        assert_eq!(p.shown(), vec!["days-off"]);
        let mut all = Picker::new("Branches", rows).exact();
        typed(&mut all, "days");
        assert_eq!(all.shown().len(), 2, "tags matched too by default");
    }

    #[test]
    fn a_header_goes_under_the_count_and_clicks_still_find_their_rows() {
        let look = Look::default();
        let mut p = Picker::new("Pick", items()).header("Or type one of your own.");
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        let count = s.iter().position(|l| l.contains("4/4")).unwrap();
        assert!(s[count + 1].contains("Or type one of your own."), "{s:#?}");
        let d = p.drawn.clone().unwrap();
        let click = Mouse {
            kind: MouseKind::Press,
            button: MouseButton::Left,
            col: d.inner.x + 5,
            row: d.rows[4].0,
            mods: Mods::NONE,
        };
        p.mouse(click, &look);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
    }

    #[test]
    fn the_chosen_row_shows_whole_below_the_rows() {
        let look = Look::default();
        let wholes = items()
            .iter()
            .map(|i| format!("{} in full\n  and what is under it", i.text))
            .collect();
        let mut p = Picker::new("Items", items()).previews(wholes);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 30));
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(
            s.iter()
                .any(|l| l.contains("Split pane to the left in full"))
        );
        assert!(s.iter().any(|l| l.contains("   and what is under it")));
        p.key(Key::new(KeyCode::Down, Mods::NONE), &look);
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(s.iter().any(|l| l.contains("Close the pane in full")));
        assert!(
            !s.iter()
                .any(|l| l.contains("Split pane to the left in full"))
        );
    }

    #[test]
    fn with_the_kit_the_query_is_the_input_atom_and_the_preview_leads_bold() {
        let look = Look::default();
        let wholes = items()
            .iter()
            .map(|i| format!("{}\nMore on it", i.text))
            .collect();
        let mut p = Picker::new("Items", items())
            .previews(wholes)
            .kit(false)
            .query("pane");
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 30));
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        let input = s.iter().position(|l| l.contains("› pane▏")).unwrap();
        assert!(s[input].contains("3/4"), "the count at the input's right");
        assert!(s[input + 1].contains("──────"), "a rule under it");
        assert!(!s.iter().any(|l| l.contains("> pane")), "no fzf prompt");
        let chosen = p.chosen().unwrap().text.clone();
        let more = s.iter().position(|l| l.contains("More on it")).unwrap();
        assert!(s[more - 1].contains(&chosen));
        let at = |row: usize, text: &str| {
            let col = s[row].find(text).unwrap();
            let col = s[row][..col].chars().count() as u16;
            buf[(col, row as u16)].style()
        };
        assert!(
            at(more - 1, &chosen).add_modifier.contains(Modifier::BOLD),
            "the first line bold"
        );
        assert!(!at(more, "More").add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn with_the_kit_a_preview_too_long_for_its_room_keeps_its_last_line() {
        let look = Look::default();
        let long = "More on it, ".repeat(30);
        let wholes = items()
            .iter()
            .map(|i| format!("{}\n{long}\nKey: M-x {}", i.text, "M-b y ".repeat(12)))
            .collect();
        let mut p = Picker::new("Items", items()).previews(wholes).kit(false);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        p.draw(&mut buf, &look);
        let s = screen(&buf);
        let key = s.iter().position(|l| l.contains("Key: M-x")).unwrap();
        assert!(
            s[key - 1].contains("Split pane to the left…"),
            "the detail cut: {s:#?}"
        );
        assert!(s[key + 1].contains("M-b y"), "the key line whole: {s:#?}");
    }

    #[test]
    fn a_free_list_gives_what_is_typed_and_takes_rows_while_up() {
        let look = Look::default();
        let mut p = Picker::new("Search", Vec::new()).free();
        typed(&mut p, "deploy");
        assert_eq!(
            p.key(Key::new(KeyCode::Enter, Mods::NONE), &look),
            Step::Close(Outcome::Picked(Picked {
                index: usize::MAX,
                value: "deploy".into(),
                query: "deploy".into(),
            }))
        );
        let mut p = Picker::new("Found", items());
        p.key(Key::new(KeyCode::Down, Mods::NONE), &look);
        assert_eq!(p.chosen().unwrap().text, "Close the pane");
        let mut more = vec![PickItem::new("Arrived first", "9")];
        more.extend(items());
        p.set_items(more);
        assert_eq!(p.shown().len(), 5);
        assert_eq!(
            p.chosen().unwrap().text,
            "Close the pane",
            "the row chosen stays chosen"
        );
    }
}
