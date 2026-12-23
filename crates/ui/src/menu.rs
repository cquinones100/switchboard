//! A menu (tmux/menu.sh, and mission control's `chooseModal`): a few
//! options, the chosen one on the highlight across its whole row with a
//! yellow bold `›` and its label bright and bold, the others in the text
//! colour, and the keys dim at the bottom. j and k (the arrows and the wheel
//! too) move, Tab and Shift-Tab go round, through easy mode's × after the
//! options; Enter or Space takes the chosen one, a number the option with
//! that number, an option's own key that option; Esc, q or Q goes back. A
//! menu whose options' keys are the point of it (Notes' Format menu,
//! `keys_first`) gives every letter and digit to its options first, so
//! its `k` and `q` are options and only the keys no option takes move or
//! close it. Its options may stand under headings (`sections`), each a
//! label the cursor passes over, kept above the first of its options in
//! sight, and left out while searching. A click
//! takes an option, a click outside closes it, and the mouse moving onto an
//! option moves the cursor there, as mission control's menus do.
//!
//! `/` searches it (`Filter`, which the boxes with a list of their own
//! share): a line under the text, `›` and what is typed, and only the
//! options whose label holds every word typed, best first by
//! `palette::rank` and in their own order among equals. While it is open
//! every printable key types into it, the arrows (and Ctrl-N, Ctrl-P) move,
//! Enter takes the chosen match, Backspace on the last character and Esc
//! show every option again, and a second Esc goes back. A menu of more than
//! five options says `/ search` among its keys.
//!
//! Text to read above the options (`body`) is wrapped to the box and cut
//! short with … when the options need the room. The box is at most 72
//! columns or two thirds of the screen, whichever is less, but never
//! narrower than its title: an option longer than that is cut with ….

use ratatui::buffer::Buffer;
use ratatui::style::Style;
use ratatui::text::Span;

use crate::Look;
use crate::describe::{self, Act, Described, Fact};
use crate::draw::{self, BoxLine, BoxSpec, Drawn, Gesture, Hit};
use crate::field::{Edit, Field};
use crate::input::{Key, KeyCode, Mods, Mouse};
use crate::kit::nav::Move;
use crate::overlay::{Outcome, Overlay, Step};

/// The search a box with a list opens with `/`: what is typed, and which
/// of the list's labels it matches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    open: bool,
    field: Field,
    /// The columns its line last gave what is typed, for a click on it.
    room: usize,
}

/// What a key did to a `Filter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filtered {
    /// It opened, typed or took a character off: the list shown changed.
    Changed,
    /// Only its cursor moved (or the key did nothing): drawn again, the
    /// list and its chosen match left as they are.
    Moved,
    /// It closed (Esc, or Backspace on its last character): every option
    /// shows again.
    Closed,
    /// It isn't the filter's: the box handles it.
    Not,
}

impl Filter {
    /// One holding `text`, being typed (`open`) or kept once typed.
    pub fn of(text: &str, open: bool) -> Filter {
        Filter {
            open,
            field: Field::new().with_text(text),
            room: 0,
        }
    }

    /// A list's filter once `key` closed it as a box's search: gone for
    /// Esc, emptied and still typed for Backspace (the sidebar's, mission control's).
    pub fn after_close(key: Key) -> Option<Filter> {
        (key.code == KeyCode::Backspace).then(|| Filter::of("", true))
    }

    /// What is typed, for a program that draws it itself.
    pub fn described(&self) -> crate::describe::Typed {
        crate::describe::Typed::of(&self.field)
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Typed into again, what it holds kept.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// No longer typed, what it holds kept, as a list's filter is once
    /// Enter takes it (the sidebar's, mission control's); whether it was.
    pub fn keep(&mut self) -> bool {
        std::mem::replace(&mut self.open, false)
    }

    /// It on a line where a list keeps it: `/`, what is typed, and while
    /// it is typed the cursor where it stands.
    pub fn spans(&self, style: Style, cursor: Style) -> Vec<Span<'static>> {
        let (before, after) = self.field.text().split_at(self.field.cursor());
        let mut out = vec![Span::styled(format!("/{before}"), style)];
        if self.open {
            out.push(Span::styled("▏", cursor));
        }
        if !after.is_empty() {
            out.push(Span::styled(after.to_string(), style));
        }
        out
    }

    pub fn typed(&self) -> &str {
        self.field.text()
    }

    /// A key: `/` opens it; while it is open, it types as a `ui::field`
    /// does, Backspace on its last character or Esc closing it, and the
    /// arrows up and down are the box's.
    pub fn key(&mut self, key: Key) -> Filtered {
        let k = key.normalized();
        if !self.open {
            if k.mods == Mods::NONE && k.code == KeyCode::Char('/') {
                self.open = true;
                return Filtered::Changed;
            }
            return Filtered::Not;
        }
        let backspace = k.code == KeyCode::Backspace && k.mods == Mods::NONE;
        if k.code == KeyCode::Esc || (backspace && self.field.is_empty()) {
            *self = Filter::default();
            return Filtered::Closed;
        }
        match self.field.key(k) {
            Edit::Changed if backspace && self.field.is_empty() => {
                *self = Filter::default();
                Filtered::Closed
            }
            Edit::Changed => Filtered::Changed,
            Edit::Moved | Edit::Same => Filtered::Moved,
            Edit::Up | Edit::Down | Edit::Not => Filtered::Not,
        }
    }

    /// A click on its line at `col` from the line's left: the cursor goes
    /// there, past the chip's end and its `› `.
    pub fn click(&mut self, col: usize) {
        if self.open {
            self.field.click_one_row(self.room, col.saturating_sub(3));
        }
    }

    /// Text pasted while it is open types into it.
    pub fn paste(&mut self, text: &str) -> bool {
        if !self.open {
            return false;
        }
        // Words pasted on lines of their own stay words apart.
        self.field.paste(text);
        true
    }

    /// Which of `labels` show, by their index: every one while nothing is
    /// typed, else those holding every word typed, best first, in their own
    /// order among equals.
    pub fn shown<S: AsRef<str>>(&self, labels: &[S]) -> Vec<usize> {
        let typed = crate::rank::normalize(self.field.text());
        if typed.is_empty() {
            return (0..labels.len()).collect();
        }
        let terms: Vec<&str> = typed.split(' ').collect();
        let matching: Vec<usize> = (0..labels.len())
            .filter(|i| {
                let label = labels[*i].as_ref().to_lowercase();
                terms.iter().all(|t| label.contains(t))
            })
            .collect();
        let rows: Vec<(String, String)> = matching
            .iter()
            .map(|i| (i.to_string(), labels[*i].as_ref().to_string()))
            .collect();
        crate::rank::rank(&typed, &rows, &[])
            .into_iter()
            .map(|r| matching[r])
            .collect()
    }

    /// Its line, `cols` wide (a box's inside less its margins): `›`, what is typed and the cursor, and
    /// how many match of how many there are at its right.
    pub fn line(&mut self, cols: usize, matched: usize, of: usize, look: &Look) -> BoxLine {
        let count = format!("{matched}/{of}");
        self.room = super::kit::input_field_room("", cols, draw::width(&count));
        BoxLine::spans(super::kit::input_field(
            "",
            &self.field,
            "type to search",
            cols,
            vec![Span::styled(
                count,
                super::kit::Tone::Dim.style(&look.theme),
            )],
            &look.theme,
            false,
            true,
        ))
    }
}

/// What a box shows in place of its options when none matches the search.
pub const NO_MATCH: &str = " No option matches";

/// The keys a list's bottom row shows while its search is open.
pub const SEARCH_KEYS: &str = "↑↓ move  ↵ take  esc all";

/// One option: its label, and a key that takes it at once, shown dim at the
/// end of its row unless `unshown` (a menu that shows no letter keys, as
/// board 54's, still taking them); or, in the key's place, a word about it
/// (`aside`, board 158's "✓ set by you"); and what it is, shown under
/// the options while it is chosen (`about`, board 192's facts of a way);
/// and a line under its row, dim, whether chosen or not (`detail`, board
/// 203's where to look under each problem).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuOption {
    pub label: String,
    pub key: Option<char>,
    pub unshown: bool,
    pub aside: String,
    /// A heading and rows of a label and its words, shown under the
    /// options while this one is chosen.
    pub about: Option<(String, Vec<(String, String)>)>,
    pub detail: String,
}

impl MenuOption {
    pub fn new(label: impl Into<String>) -> MenuOption {
        MenuOption {
            label: label.into(),
            key: None,
            unshown: false,
            aside: String::new(),
            about: None,
            detail: String::new(),
        }
    }

    /// What it is, under the options while it is chosen: a heading, then
    /// each row's label dim and its words beside it, wrapped under them.
    pub fn about(mut self, heading: impl Into<String>, rows: Vec<(String, String)>) -> MenuOption {
        self.about = Some((heading.into(), rows));
        self
    }

    /// A line under its row, dim, shown whether it is chosen or not, which
    /// a click on takes it as its row does.
    pub fn detail(mut self, text: impl Into<String>) -> MenuOption {
        self.detail = text.into();
        self
    }

    /// A word about it, dim at the end of its row where a key would be.
    pub fn aside(mut self, text: impl Into<String>) -> MenuOption {
        self.aside = text.into();
        self
    }

    pub fn key(mut self, key: char) -> MenuOption {
        self.key = Some(key);
        self
    }

    /// A key that takes it at once, left off its row.
    pub fn unshown_key(mut self, key: char) -> MenuOption {
        self.key = Some(key);
        self.unshown = true;
        self
    }
}

/// A line of a menu's options: a heading over the options after it, an
/// option's row, or the line under it (`MenuOption::detail`), each by the
/// option's place among those shown, wrapped to as many lines as it takes.
#[derive(Debug, PartialEq, Eq)]
enum Row {
    Heading(String),
    Option(usize),
    Detail(usize, String),
}

pub struct Menu {
    kind: &'static str,
    unsaved: bool,
    title: String,
    /// The heading over an option, by the option's index.
    headings: Vec<(usize, String)>,
    /// Its options' keys come before the keys that move and close it.
    keys_first: bool,
    /// Any key but ↑↓, Tab, Enter, Esc and `y` (its first option, as a
    /// [Y/n] question's yes) dismisses it, as that question takes any other
    /// key as no.
    strict: bool,
    body: String,
    /// A heading and text under the options and what the chosen one is.
    foot: Option<(String, String)>,
    /// Lines under the options, each a dim label and its text (board 222's
    /// programs, worktree and what would be lost).
    under: Vec<(String, String)>,
    options: Vec<MenuOption>,
    /// The search `/` opens, and the options it shows, by their index.
    filter: Filter,
    /// The line the search was last drawn on, while it is open.
    search_line: Option<usize>,
    shown: Vec<usize>,
    /// The chosen one of those shown; one past the last is the close button
    /// (Tab).
    cursor: usize,
    close_lit: bool,
    drawn: Option<Drawn>,
    /// Where it opens: the middle, or beside the click that opened it.
    place: draw::Place,
    /// Which of the box's lines is the first row of options, and the
    /// option on each of its lines that holds one, by its place among those
    /// shown.
    first_line: usize,
    option_lines: Vec<(usize, usize)>,
    /// How wide its inside was drawn with the search closed, which it
    /// keeps while searching.
    closed_width: Option<usize>,
}

impl Menu {
    /// It stands between you and something typed, which closing it from
    /// outside would lose (`Overlay::unsaved`).
    pub fn holding_text(mut self) -> Menu {
        self.unsaved = true;
        self
    }

    pub fn new(title: impl Into<String>, options: Vec<MenuOption>) -> Menu {
        Menu {
            kind: "menu",
            unsaved: false,
            title: title.into(),
            headings: Vec::new(),
            keys_first: false,
            strict: false,
            body: String::new(),
            foot: None,
            under: Vec::new(),
            shown: (0..options.len()).collect(),
            options,
            filter: Filter::default(),
            search_line: None,
            cursor: 0,
            close_lit: false,
            drawn: None,
            place: draw::Place::Center,
            first_line: 0,
            option_lines: Vec::new(),
            closed_width: None,
        }
    }

    /// A menu of options under headings, each heading's options in its
    /// order; `Outcome::Chose` counts the options alone.
    pub fn sections(title: impl Into<String>, sections: Vec<(String, Vec<MenuOption>)>) -> Menu {
        let mut headings = Vec::new();
        let mut options = Vec::new();
        for (heading, under) in sections {
            headings.push((options.len(), heading));
            options.extend(under);
        }
        let mut menu = Menu::new(title, options);
        menu.headings = headings;
        menu
    }

    /// Its options' keys come first: every letter and digit an option
    /// takes is that option's, rather than a key that moves or closes.
    pub fn keys_first(mut self) -> Menu {
        self.keys_first = true;
        self
    }

    /// Takes the place of a [Y/n] question: `y` takes its first option, as
    /// the question's yes, and any key but ↑↓, Tab, Enter and Esc
    /// dismisses it, so a key meant as no is never an option.
    pub fn strict(mut self) -> Menu {
        self.strict = true;
        self
    }

    /// What kind of box it is (`Overlay::kind`), for a menu its program
    /// tells apart from the rest.
    pub fn named(mut self, kind: &'static str) -> Menu {
        self.kind = kind;
        self
    }

    /// The heading over the option at `i`, when one starts there.
    fn heading_at(&self, i: usize) -> Option<&str> {
        self.headings
            .iter()
            .find(|(at, _)| *at == i)
            .map(|(_, h)| h.as_str())
    }

    /// A menu of labels alone.
    pub fn of(title: impl Into<String>, labels: &[&str]) -> Menu {
        Menu::new(title, labels.iter().map(|l| MenuOption::new(*l)).collect())
    }

    /// Text shown above the options.
    pub fn body(mut self, text: impl Into<String>) -> Menu {
        self.body = text.into();
        self
    }

    /// A heading and text under the options (board 192's "Changing it").
    pub fn foot(mut self, heading: impl Into<String>, text: impl Into<String>) -> Menu {
        self.foot = Some((heading.into(), text.into()));
        self
    }

    /// Lines under the options, each a dim label (empty for none) and its
    /// text, whatever option is chosen.
    pub fn under(mut self, lines: Vec<(String, String)>) -> Menu {
        self.under = lines;
        self
    }

    /// The lines under the options: the chosen option's `about`, then the
    /// `under` lines, then the foot, `inner` wide, as many as the tallest option's take, so the
    /// box keeps its size as the cursor moves.
    fn below(&self, inner: usize, look: &Look) -> Vec<BoxLine> {
        let about_of = |o: &MenuOption| -> Vec<BoxLine> {
            let Some((heading, rows)) = &o.about else {
                return Vec::new();
            };
            let label_w = rows.iter().map(|(l, _)| draw::width(l)).max().unwrap_or(0) + 2;
            let room = inner.saturating_sub(label_w + 2).max(10);
            let mut lines = vec![
                BoxLine::blank(),
                BoxLine::text(format!(" {heading}"), look.bold_bright()),
            ];
            for (label, words) in rows {
                for (n, part) in draw::wrap(words, room).into_iter().enumerate() {
                    let left = if n == 0 { label.as_str() } else { "" };
                    let pad = " ".repeat(label_w - draw::width(left));
                    lines.push(BoxLine::spans(vec![
                        ratatui::text::Span::styled(format!(" {left}{pad}"), look.dim()),
                        ratatui::text::Span::styled(part, look.text()),
                    ]));
                }
            }
            lines
        };
        let tallest = self
            .options
            .iter()
            .map(|o| about_of(o).len())
            .max()
            .unwrap_or(0);
        let mut lines = self
            .shown
            .get(self.cursor)
            .map(|i| about_of(&self.options[*i]))
            .unwrap_or_default();
        lines.resize_with(tallest, BoxLine::blank);
        if !self.under.is_empty() {
            lines.push(BoxLine::blank());
        }
        for (label, text) in &self.under {
            let room = inner.saturating_sub(draw::width(label) + 2).max(10);
            for (n, part) in draw::wrap(text, room).into_iter().enumerate() {
                let left = if n == 0 {
                    label.clone()
                } else {
                    " ".repeat(draw::width(label))
                };
                lines.push(BoxLine::spans(vec![
                    ratatui::text::Span::styled(format!(" {left}"), look.dim()),
                    ratatui::text::Span::styled(part, look.text()),
                ]));
            }
        }
        if let Some((heading, text)) = &self.foot {
            lines.push(BoxLine::blank());
            lines.push(BoxLine::text(format!(" {heading}"), look.bold_bright()));
            for part in draw::wrap(text, inner.saturating_sub(2)) {
                lines.push(BoxLine::text(format!(" {part}"), look.text()));
            }
        }
        lines
    }

    /// The option chosen when it opens.
    pub fn at(mut self, cursor: usize) -> Menu {
        self.cursor = cursor.min(self.options.len().saturating_sub(1));
        self
    }

    /// The chosen option, by its index among them all (one past the last
    /// is the close button).
    pub fn cursor(&self) -> usize {
        self.shown
            .get(self.cursor)
            .copied()
            .unwrap_or(self.options.len())
    }

    fn take(&self) -> Step {
        match self.shown.get(self.cursor) {
            Some(i) => Step::Close(Outcome::Chose(*i)),
            None if self.cursor == self.shown.len() && !self.filter.is_open() => {
                Step::Close(Outcome::Dismissed)
            }
            None => Step::Same,
        }
    }

    fn stops(&self, look: &Look) -> usize {
        self.shown.len() + usize::from(look.close)
    }

    /// Its options replaced, its search, the option chosen (by its label,
    /// else its place among those shown) and where it opened kept: a box
    /// that follows what it lists while it is open.
    pub fn set_options(&mut self, options: Vec<MenuOption>) {
        let at = self.cursor;
        let on_close = !self.shown.is_empty() && at == self.shown.len();
        // What was drawn no longer says which row is where.
        self.option_lines.clear();
        let chosen = self.shown.get(at).map(|&i| self.options[i].label.clone());
        self.options = options;
        self.refilter();
        let same = chosen.and_then(|label| {
            self.shown
                .iter()
                .position(|&i| self.options[i].label == label)
        });
        self.cursor = match (on_close, same) {
            (true, _) => self.shown.len(),
            (_, Some(same)) => same,
            _ => at.min(self.shown.len().saturating_sub(1)),
        };
    }

    fn refilter(&mut self) {
        let labels: Vec<&str> = self.options.iter().map(|o| o.label.as_str()).collect();
        self.shown = self.filter.shown(&labels);
        self.cursor = 0;
    }

    fn keys(&self) -> &'static str {
        if self.filter.is_open() {
            SEARCH_KEYS
        } else {
            self.closed_keys()
        }
    }

    /// Its keys with the search closed, which its width follows either
    /// way, so the search opening never wraps its text again.
    fn closed_keys(&self) -> &'static str {
        if self.options.len() > 5 {
            KEYS_SEARCH
        } else {
            KEYS
        }
    }
}

/// The keys a menu takes, on its bottom row.
/// Board 0's: the arrows, Enter and Esc, never a letter key.
pub const KEYS: &str = "↑↓ move  ↵ choose  esc close";
/// A long menu's, which says it searches.
const KEYS_SEARCH: &str = "↑↓ move  ↵ choose  / search  esc close";

/// A footer's keys as the kit's (key, what it does) pairs: two spaces
/// between pairs, the key up to the first space in each.
fn hint_pairs(keys: &str) -> Vec<(&str, &str)> {
    keys.split("  ")
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once(' ').unwrap_or((pair, "")))
        .collect()
}

/// The widest a menu's inside is on a screen `cols` wide: its box 72
/// columns or two thirds of the screen, whichever is less.
fn widest(cols: usize) -> usize {
    (cols * 2 / 3).min(72).saturating_sub(2)
}

/// The widest an option's label (one with no key of its own) is drawn on
/// a screen `cols` wide, before it is cut.
pub fn label_room(cols: usize) -> usize {
    widest(cols).saturating_sub(5)
}

/// The row one step from `at` toward `down` in a list of `n`, wrapping:
/// Down on the last row goes to the first and Up on the first to the last.
/// Every menu, picker and box list moves its arrows, `j`/`k` and
/// `C-n`/`C-p` through it, so they all wrap alike; PageUp, PageDown, Home,
/// End and the wheel still stop at the ends. An `at` past the list (a
/// menu's close button) steps to its first row down and its last up.
pub fn wrap_step(at: usize, n: usize, down: bool) -> usize {
    match (n, down) {
        (0, _) => 0,
        (_, true) if at + 1 >= n => 0,
        (_, true) => at + 1,
        (_, false) if at == 0 => n - 1,
        (_, false) => at.min(n) - 1,
    }
}

impl Overlay for Menu {
    fn unsaved(&self) -> bool {
        self.unsaved
    }

    fn kept(&self) -> Option<crate::overlay::Kept> {
        Some(crate::overlay::Kept {
            typed: self.filter.typed().to_string(),
            chosen: self
                .shown
                .get(self.cursor)
                .map(|&i| self.options[i].label.clone()),
        })
    }

    fn restore(&mut self, kept: &crate::overlay::Kept) {
        if !kept.typed.is_empty() {
            self.filter.open = true;
            self.filter.field = Field::new().with_text(&kept.typed);
        }
        self.refilter();
        if let Some(at) = kept.chosen.as_ref().and_then(|label| {
            self.shown
                .iter()
                .position(|&i| self.options[i].label == *label)
        }) {
            self.cursor = at;
        }
    }

    fn drawn(&self) -> Option<&crate::draw::Drawn> {
        self.drawn.as_ref()
    }

    fn kind(&self) -> &'static str {
        self.kind
    }

    fn described(&self) -> Option<Described> {
        let searching = self.filter.is_open();
        let options = self.shown.iter().map(|&i| {
            let option = &self.options[i];
            let heading = self.heading_at(i).filter(|_| !searching);
            describe::MenuRow {
                heading: heading.map(str::to_string),
                label: option.label.clone(),
                key: option.key.filter(|_| !option.unshown),
                aside: option.aside.clone(),
                detail: option.detail.clone(),
            }
        });
        let chosen = self.shown.get(self.cursor).map(|&i| &self.options[i]);
        let about = chosen.and_then(|o| o.about.as_ref());
        Some(Described::Menu(describe::Menu {
            title: self.title.clone(),
            body: self.body.trim().to_string(),
            search: searching.then(|| describe::Typed::of(&self.filter.field)),
            of: self.options.len(),
            options: options.collect(),
            chosen: self.cursor,
            about: about.map(|(heading, rows)| describe::About {
                heading: heading.clone(),
                facts: Fact::all(rows),
            }),
            under: Fact::all(&self.under),
            foot: self.foot.as_ref().map(|(l, w)| Fact::new(l, w)),
        }))
    }

    fn act(&mut self, act: Act) -> Step {
        match act {
            Act::Go(row) if row < self.shown.len() && row != self.cursor => {
                self.cursor = row;
                Step::Redraw
            }
            Act::Take(row) => match self.shown.get(row) {
                Some(&i) => Step::Close(Outcome::Chose(i)),
                None => Step::Same,
            },
            Act::Close => Step::Close(Outcome::Dismissed),
            _ => Step::Same,
        }
    }

    fn stands_out(&self) -> Option<ratatui::layout::Rect> {
        self.drawn.as_ref().map(|d| d.outer)
    }

    fn draw(&mut self, buf: &mut Buffer, look: &Look) {
        let area = buf.area;
        let close_w = if look.close {
            draw::width(draw::CLOSE)
        } else {
            0
        };
        let inner = widest(area.width as usize)
            .max(draw::width(&self.title) + 6 + close_w)
            .max(draw::width(self.closed_keys()) + 3)
            .min((area.width as usize).saturating_sub(2));
        let searching = self.filter.is_open();
        let search_w = self.closed_width.unwrap_or(inner);
        let below = self.below(inner, look);
        let room = (area.height as usize)
            .saturating_sub(6 + below.len())
            .max(1);
        let n = self.shown.len();
        // The options come first, every one shown, or those around the
        // chosen one; the text takes what room is left with the search
        // closed. The search's line comes out of the options' room, never
        // the text's, so a request whose answers a menu offers (which it
        // offers only with the request whole above them, among a tab's many
        // choices) stays whole; only a menu of one or two options under a
        // long text gives the text's last rows up, so a match still shows.
        let closed_room = room.saturating_sub(self.options.len().min(room) + 1);
        let body_room = if searching {
            closed_room.min(room.saturating_sub(4))
        } else {
            closed_room
        };
        let said = if self.body.trim().is_empty() {
            Vec::new()
        } else {
            draw::wrap(self.body.trim(), inner.saturating_sub(2))
        };
        let shown: Vec<String> = if body_room < 1 {
            Vec::new()
        } else if said.len() > body_room {
            let mut s = said[..body_room - 1].to_vec();
            s.push("…".into());
            s
        } else {
            said
        };
        // The rows of options: each option, under its heading when the
        // search is closed.
        let rows: Vec<Row> = self
            .shown
            .iter()
            .enumerate()
            .flat_map(|(at, i)| {
                let heading = self.heading_at(*i).filter(|_| !searching);
                let detail = draw::wrap(&self.options[*i].detail, inner.saturating_sub(5))
                    .into_iter()
                    .filter(|l| !l.is_empty())
                    .map(move |l| Row::Detail(at, l));
                heading
                    .map(|h| Row::Heading(h.to_string()))
                    .into_iter()
                    .chain([Row::Option(at)])
                    .chain(detail)
            })
            .collect();
        let total = rows.len();
        let fits = if searching {
            let taken = shown.len() + usize::from(!shown.is_empty()) + 2;
            total.min(room.saturating_sub(taken).max(1))
        } else {
            total.min(room)
        };
        let cursor_row = rows
            .iter()
            .position(|r| *r == Row::Option(self.cursor.min(n.saturating_sub(1))))
            .unwrap_or(0);
        // Its heading in sight with it.
        let lead = usize::from(cursor_row > 0 && matches!(rows[cursor_row - 1], Row::Heading(_)));
        let first = (cursor_row - lead)
            .saturating_sub(fits.saturating_sub(lead) / 2)
            .min(total.saturating_sub(fits));
        let mut lines: Vec<BoxLine> = shown
            .iter()
            .map(|l| BoxLine::text(format!(" {l}"), look.text()))
            .collect();
        if !lines.is_empty() {
            lines.push(BoxLine::blank());
        }
        self.search_line = searching.then_some(lines.len());
        if searching {
            lines.push(
                self.filter
                    .line(search_w.saturating_sub(2), n, self.options.len(), look),
            );
            lines.push(BoxLine::blank());
            if n == 0 {
                lines.push(BoxLine::text(NO_MATCH, look.dim()));
            }
        }
        self.first_line = lines.len();
        self.option_lines.clear();
        // A row is `   label` and, two columns past the longest label, its
        // key, inside the box's margin of a column each side.
        let keyed = self.options.iter().any(|o| o.key.is_some() && !o.unshown);
        let aside_w = self
            .options
            .iter()
            .map(|o| draw::width(&o.aside))
            .max()
            .unwrap_or(0);
        let label_room = if aside_w > 0 {
            inner.saturating_sub(7 + aside_w)
        } else if keyed {
            inner.saturating_sub(8)
        } else {
            inner.saturating_sub(5)
        };
        let labels: Vec<String> = self
            .options
            .iter()
            .map(|o| draw::cut(&o.label, label_room))
            .collect();
        let key_col = labels.iter().map(|l| draw::width(l)).max().unwrap_or(0) + 5;
        for row in rows.iter().skip(first).take(fits) {
            let at = match row {
                Row::Option(at) => *at,
                Row::Detail(at, text) => {
                    let chosen = *at == self.cursor;
                    self.option_lines.push((lines.len(), *at));
                    lines.push(
                        BoxLine::text(format!("     {text}"), look.dim())
                            .fill(chosen.then_some(look.theme.highlight))
                            .clickable(),
                    );
                    continue;
                }
                Row::Heading(heading) => {
                    lines.push(BoxLine::spans(super::kit::label(
                        heading,
                        super::kit::Tone::Dim,
                        None,
                        key_col + 2,
                        &look.theme,
                    )));
                    continue;
                }
            };
            let i = &self.shown[at];
            let chosen = at == self.cursor;
            self.option_lines.push((lines.len(), at));
            let mut spans = super::kit::option(
                &labels[*i],
                self.options[*i].key.filter(|_| !self.options[*i].unshown),
                key_col,
                chosen,
                &look.theme,
            );
            let aside = &self.options[*i].aside;
            if !aside.is_empty() {
                let pad = key_col.saturating_sub(3 + draw::width(&labels[*i]));
                spans.push(ratatui::text::Span::raw(" ".repeat(pad)));
                let tone = if chosen {
                    super::kit::Tone::Accent
                } else {
                    super::kit::Tone::Dim
                };
                spans.push(ratatui::text::Span::styled(
                    aside.clone(),
                    tone.style(&look.theme),
                ));
            }
            lines.push(
                BoxLine::spans(spans)
                    .fill(chosen.then_some(look.theme.highlight))
                    .clickable(),
            );
        }
        let wide = !shown.is_empty() || !below.is_empty();
        lines.extend(below);
        let mut spec = BoxSpec::new(&self.title, &lines);
        spec.keys = Some(self.keys());
        if searching {
            spec.width = search_w as u16;
        } else if wide {
            spec.width = inner as u16;
        }
        spec.close_lit = self.cursor == n || self.close_lit;
        spec.place = self.place;
        let drawn = draw::draw_box(buf, &spec, look);
        // The keys row again, each key in the accent and what it does dim,
        // as every footer's.
        if drawn.inner.height >= 2 {
            let hints = super::kit::hints(&hint_pairs(self.keys()), &look.theme);
            draw::put_line(
                buf,
                drawn.inner.x + 1,
                drawn.inner.bottom() - 1,
                drawn.inner.width.saturating_sub(1),
                &ratatui::text::Line::from(hints),
            );
        }
        if !searching {
            self.closed_width = Some(drawn.inner.width as usize);
        }
        // Its window follows the cursor, so its scroll bar only shows where
        // it is.
        draw::edge_bar(buf, &drawn, (self.first_line, fits), (total, first), look);
        self.drawn = Some(drawn);
    }

    fn open_near(&mut self, (x, y): (u16, u16)) {
        self.place = draw::Place::Near { x, y };
    }

    fn key(&mut self, key: Key, look: &Look) -> Step {
        if self.options.is_empty() {
            return Step::Close(Outcome::Dismissed);
        }
        let answers_or_moves = key.mods == Mods::NONE
            && matches!(
                key.code,
                KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::Tab
                    | KeyCode::BackTab
                    | KeyCode::Enter
                    | KeyCode::Esc
            );
        let yes = (key.mods == Mods::NONE || key.mods == Mods::SHIFT)
            && matches!(key.code, KeyCode::Char('y' | 'Y'));
        if self.strict && yes {
            return Step::Close(Outcome::Chose(0));
        }
        if self.strict && !answers_or_moves {
            return Step::Close(Outcome::Dismissed);
        }
        match self.filter.key(key) {
            Filtered::Changed | Filtered::Closed => {
                self.refilter();
                return Step::Redraw;
            }
            Filtered::Moved => return Step::Redraw,
            Filtered::Not => {}
        }
        let n = self.shown.len();
        if self.filter.is_open() {
            let ctrl = key.mods == Mods::CTRL;
            let to = match key.code {
                _ if let Some(by) = crate::kit::nav::typing_rows(key) => {
                    wrap_step(self.cursor, n, by > 0)
                }
                KeyCode::Tab => self.cursor + 1,
                KeyCode::BackTab => self.cursor.saturating_sub(1),
                KeyCode::Enter => return self.take(),
                KeyCode::Char('c') if ctrl => return Step::Close(Outcome::Dismissed),
                _ => return Step::Same,
            }
            .min(n.saturating_sub(1));
            if to == self.cursor {
                return Step::Same;
            }
            self.cursor = to;
            return Step::Redraw;
        }
        // An option's own key, but never one the menu moves or closes with
        // unless its options' keys come first.
        // A capital may come with Shift held, as a terminal reporting keys
        // in full sends it: it is the capital alone.
        let capital = matches!(key.code, KeyCode::Char(c) if c.is_uppercase());
        let plain = key.mods == Mods::NONE || (key.mods == Mods::SHIFT && capital);
        if plain
            && let KeyCode::Char(c) = key.code
            && (self.keys_first || (!"jkgGqQ /".contains(c) && !c.is_ascii_digit()))
            && let Some(i) = self.options.iter().position(|o| o.key == Some(c))
        {
            return Step::Close(Outcome::Chose(i));
        }
        let ctrl = key.mods == Mods::CTRL;
        let moved = |to: usize, cursor: &mut usize| {
            if to == *cursor {
                Step::Same
            } else {
                *cursor = to;
                Step::Redraw
            }
        };
        match crate::kit::nav::step(key) {
            Some(Move::Down) => return moved(wrap_step(self.cursor, n, true), &mut self.cursor),
            Some(Move::Up) => return moved(wrap_step(self.cursor, n, false), &mut self.cursor),
            Some(Move::Top) => return moved(0, &mut self.cursor),
            Some(Move::Bottom) => return moved(n - 1, &mut self.cursor),
            _ => {}
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => {
                let by = crate::form::tab_by(&key).unwrap_or(1);
                let to = crate::form::step_index(self.cursor, self.stops(look), by);
                moved(to, &mut self.cursor)
            }
            KeyCode::Enter | KeyCode::Char(' ') if plain => self.take(),
            KeyCode::Char(c @ '1'..='9') if plain && !self.keys_first => {
                let i = c as usize - '1' as usize;
                if i < n {
                    Step::Close(Outcome::Chose(i))
                } else {
                    Step::Same
                }
            }
            KeyCode::Esc | KeyCode::Char('q' | 'Q') if plain => Step::Close(Outcome::Dismissed),
            KeyCode::Char('c') if ctrl => Step::Close(Outcome::Dismissed),
            _ => Step::Same,
        }
    }

    fn paste(&mut self, text: &str, _look: &Look) -> Step {
        if self.filter.paste(text) {
            self.refilter();
            Step::Redraw
        } else {
            Step::Same
        }
    }

    fn mouse(&mut self, mouse: Mouse, _look: &Look) -> Step {
        let Some(drawn) = &self.drawn else {
            return Step::Same;
        };
        let hit = drawn.hit(mouse.col, mouse.row);
        let option = match hit {
            Hit::Line(i, _) => self
                .option_lines
                .iter()
                .find(|(line, _)| *line == i)
                .map(|(_, at)| *at),
            _ => None,
        };
        let n = self.shown.len();
        match draw::gesture(&mouse) {
            Gesture::Click => match (hit, option) {
                (_, Some(o)) => match self.shown.get(o) {
                    Some(&i) => Step::Close(Outcome::Chose(i)),
                    None => Step::Same,
                },
                (Hit::Line(i, col), _) if Some(i) == self.search_line => {
                    self.filter.click(col as usize);
                    Step::Redraw
                }
                (Hit::Close | Hit::Outside, _) => Step::Close(Outcome::Dismissed),
                _ => Step::Same,
            },
            // The wheel moves through the options.
            Gesture::WheelDown if n > 0 => {
                self.cursor = (self.cursor + 1).min(n - 1);
                Step::Redraw
            }
            Gesture::WheelUp => {
                self.cursor = self.cursor.min(n).saturating_sub(1);
                Step::Redraw
            }
            Gesture::Move => {
                let over_close = hit == Hit::Close;
                let mut changed = over_close != self.close_lit;
                self.close_lit = over_close;
                if let Some(o) = option
                    && o != self.cursor
                {
                    self.cursor = o;
                    changed = true;
                }
                if changed { Step::Redraw } else { Step::Same }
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

    fn menu() -> Menu {
        Menu::new(
            "What now?",
            vec![
                MenuOption::new("Open it"),
                MenuOption::new("Copy its link").key('c'),
                MenuOption::new("Leave it"),
            ],
        )
    }

    #[test]
    fn a_strict_menu_takes_any_other_key_as_dismissing_it() {
        let look = Look::default();
        let mut menu = Menu::new(
            "Close?",
            vec![MenuOption::new("Close"), MenuOption::new("Cancel")],
        )
        .strict();
        for code in [
            KeyCode::Char(' '),
            KeyCode::Char('1'),
            KeyCode::Char('n'),
            KeyCode::Char('j'),
            KeyCode::Char('G'),
        ] {
            assert!(matches!(
                menu.key(Key::new(code, Mods::NONE), &look),
                Step::Close(Outcome::Dismissed)
            ));
        }
        assert!(matches!(
            menu.key(Key::new(KeyCode::Char('y'), Mods::NONE), &look),
            Step::Close(Outcome::Chose(0))
        ));
        assert!(matches!(
            menu.key(Key::new(KeyCode::Down, Mods::NONE), &look),
            Step::Redraw
        ));
        assert!(matches!(
            menu.key(Key::new(KeyCode::Enter, Mods::NONE), &look),
            Step::Close(Outcome::Chose(1))
        ));
    }

    #[test]
    fn keys_move_and_choose() {
        let look = Look::default();
        let mut m = menu();
        assert_eq!(m.key(Key::plain(KeyCode::Char('j')), &look), Step::Redraw);
        assert_eq!(m.key(Key::plain(KeyCode::Down), &look), Step::Redraw);
        assert_eq!(
            m.key(Key::plain(KeyCode::Enter), &look),
            Step::Close(Outcome::Chose(2))
        );
        let mut m = menu();
        assert_eq!(
            m.key(Key::plain(KeyCode::Char('2')), &look),
            Step::Close(Outcome::Chose(1))
        );
        let mut m = menu();
        assert_eq!(
            m.key(Key::plain(KeyCode::Char('c')), &look),
            Step::Close(Outcome::Chose(1))
        );
        let mut m = menu();
        assert_eq!(
            m.key(Key::plain(KeyCode::Esc), &look),
            Step::Close(Outcome::Dismissed)
        );
        let mut m = menu();
        m.key(Key::plain(KeyCode::BackTab), &look);
        assert_eq!(m.cursor(), 2, "Shift-Tab goes round to the last");
        m.key(Key::plain(KeyCode::Tab), &look);
        assert_eq!(m.cursor(), 0);
    }

    #[test]
    fn its_footer_reads_as_board_0_with_the_keys_in_the_accent() {
        let look = Look::default();
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        menu().draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(
            s.iter().any(|l| l.contains("↑↓ move  ↵ choose  esc close")),
            "{s:#?}"
        );
        assert!(!s.iter().any(|l| l.contains("jk")), "no letter keys");
        let y = s.iter().position(|l| l.contains("↑↓ move")).unwrap() as u16;
        let x = (0..80u16).find(|x| buf[(*x, y)].symbol() == "↵").unwrap();
        let accent = crate::kit::Tone::Accent.style(&look.theme).fg;
        assert_eq!(buf[(x, y)].style().fg, accent, "the key in the accent");
        assert_ne!(buf[(x + 2, y)].style().fg, accent, "what it does dim");

        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        long().draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(
            s.iter()
                .any(|l| l.contains("↑↓ move  ↵ choose  / search  esc close")),
            "{s:#?}"
        );
    }

    #[test]
    fn the_chosen_option_s_about_shows_under_the_options_the_box_keeping_its_size() {
        let look = Look::default();
        let rows = |w: &str| {
            vec![
                ("a tab".to_string(), w.to_string()),
                ("never".to_string(), "pushes".to_string()),
            ]
        };
        let mut m = Menu::new(
            "How it lands",
            vec![
                MenuOption::new("Queue").about("The queue", rows("tests trains")),
                MenuOption::new("Direct").about("Straight", rows("pushes it")),
            ],
        )
        .foot("Changing it", "From the next landing.");
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        m.draw(&mut buf, &look);
        let first = screen(&buf);
        assert!(
            first.iter().any(|l| l.contains("a tab  tests trains")),
            "{first:#?}"
        );
        assert!(
            first.iter().any(|l| l.contains("From the next landing.")),
            "{first:#?}"
        );
        let tall = |s: &[String]| s.iter().filter(|l| l.contains('│')).count();
        m.key(Key::plain(KeyCode::Down), &look);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        m.draw(&mut buf, &look);
        let second = screen(&buf);
        assert!(
            second.iter().any(|l| l.contains("a tab  pushes it")),
            "{second:#?}"
        );
        assert!(!second.iter().any(|l| l.contains("tests trains")));
        assert_eq!(tall(&first), tall(&second), "the box keeps its size");
    }

    fn typed(m: &mut Menu, text: &str, look: &Look) {
        for c in text.chars() {
            m.key(Key::plain(KeyCode::Char(c)), look);
        }
    }

    fn long() -> Menu {
        Menu::new(
            "Tab",
            vec![
                MenuOption::new("Open its PR").key('o'),
                MenuOption::new("Copy its branch").key('c'),
                MenuOption::new("Land it").key('l'),
                MenuOption::new("Rename it"),
                MenuOption::new("Close it"),
                MenuOption::new("Plan the landing"),
            ],
        )
    }

    #[test]
    fn up_on_the_first_option_chooses_the_last_and_down_on_the_last_the_first() {
        let look = Look::default();
        let mut m = menu();
        assert_eq!(m.key(Key::plain(KeyCode::Up), &look), Step::Redraw);
        assert_eq!(m.cursor, 2);
        assert_eq!(m.key(Key::plain(KeyCode::Down), &look), Step::Redraw);
        assert_eq!(m.cursor, 0);
        m.key(Key::plain(KeyCode::Char('k')), &look);
        assert_eq!(m.cursor, 2);
        m.key(Key::plain(KeyCode::Char('j')), &look);
        assert_eq!(m.cursor, 0);
        m.key(Key::new(KeyCode::Char('p'), Mods::CTRL), &look);
        assert_eq!(m.cursor, 2);
        m.key(Key::new(KeyCode::Char('n'), Mods::CTRL), &look);
        assert_eq!(m.cursor, 0);
        // End and Home still stop at the ends.
        m.key(Key::plain(KeyCode::End), &look);
        assert_eq!(m.key(Key::plain(KeyCode::End), &look), Step::Same);
        m.key(Key::plain(KeyCode::Home), &look);
        assert_eq!(m.key(Key::plain(KeyCode::Home), &look), Step::Same);
    }

    #[test]
    fn moving_the_search_cursor_keeps_the_chosen_match() {
        let look = Look::default();
        let mut m = long();
        m.key(Key::plain(KeyCode::Char('/')), &look);
        typed(&mut m, "lan", &look);
        m.key(Key::plain(KeyCode::Down), &look);
        assert_eq!(m.cursor(), 5);
        assert_eq!(m.key(Key::plain(KeyCode::Left), &look), Step::Redraw);
        assert_eq!(m.cursor(), 5);
        m.key(Key::new(KeyCode::Enter, Mods::SHIFT), &look);
        assert_eq!(m.cursor(), 5);
        assert!(m.filter.is_open());
    }

    #[test]
    fn a_searched_menu_wraps_over_its_matches() {
        let look = Look::default();
        let mut m = long();
        m.key(Key::plain(KeyCode::Char('/')), &look);
        typed(&mut m, "lan", &look);
        assert_eq!(m.shown, vec![2, 5]);
        m.key(Key::plain(KeyCode::Up), &look);
        assert_eq!(m.cursor(), 5, "the last match");
        m.key(Key::plain(KeyCode::Down), &look);
        assert_eq!(m.cursor(), 2, "the first match");
    }

    #[test]
    fn wrap_step_wraps_and_steps_back_from_past_the_list() {
        assert_eq!(wrap_step(0, 3, false), 2);
        assert_eq!(wrap_step(2, 3, true), 0);
        assert_eq!(wrap_step(1, 3, true), 2);
        assert_eq!(wrap_step(3, 3, false), 2, "from the close button");
        assert_eq!(wrap_step(3, 3, true), 0);
        assert_eq!(wrap_step(0, 0, true), 0);
    }

    #[test]
    fn options_replaced_keep_the_chosen_one_and_the_search() {
        let look = Look::default();
        let opts = |labels: &[&str]| labels.iter().map(|l| MenuOption::new(*l)).collect();
        let mut m = Menu::new("Health", opts(&["saves", "Fathom", "GitHub"])).at(1);
        m.set_options(opts(&["Fathom", "GitHub"]));
        assert_eq!(m.cursor(), 0, "Fathom still chosen, the row above it gone");
        m.set_options(opts(&["Linear", "GitHub"]));
        assert_eq!(m.cursor(), 0, "gone: its place");
        // A search that matched nothing chooses the first match it gains.
        m.key(Key::plain(KeyCode::Char('/')), &look);
        typed(&mut m, "slack", &look);
        m.set_options(opts(&["Linear", "Slack"]));
        assert_eq!(m.cursor(), 1, "Slack, the one match, chosen");
    }

    #[test]
    fn slash_searches_the_options_and_enter_takes_the_chosen_match() {
        let look = Look::default();
        let mut m = long();
        assert_eq!(m.key(Key::plain(KeyCode::Char('/')), &look), Step::Redraw);
        typed(&mut m, "lan", &look);
        assert_eq!(m.shown, vec![2, 5], "only those matching, best first");
        assert_eq!(m.cursor(), 2, "the cursor on the first match");
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        m.draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(s.iter().any(|l| l.contains("› lan▏")), "{s:#?}");
        assert!(s.iter().any(|l| l.contains("2/6")));
        assert!(!s.iter().any(|l| l.contains("Rename it")));
        assert!(s.iter().any(|l| l.contains("esc all")));
        m.key(Key::plain(KeyCode::Down), &look);
        assert_eq!(
            m.key(Key::plain(KeyCode::Enter), &look),
            Step::Close(Outcome::Chose(5))
        );
    }

    #[test]
    fn an_unshown_key_still_takes_its_option_but_is_left_off_its_row() {
        let look = Look::default();
        let mut m = Menu::new(
            "Planning",
            vec![
                MenuOption::new("Join the Meet").unshown_key('o'),
                MenuOption::new("Going").unshown_key('y'),
            ],
        );
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        m.draw(&mut buf, &look);
        let s = screen(&buf);
        let row = s.iter().find(|l| l.contains("Going")).unwrap();
        assert!(
            !row.trim_end()
                .trim_end_matches('│')
                .trim_end()
                .ends_with('y'),
            "{row}"
        );
        assert_eq!(
            m.key(Key::plain(KeyCode::Char('y')), &look),
            Step::Close(Outcome::Chose(1))
        );
    }

    #[test]
    fn while_searching_numbers_and_an_options_key_type() {
        let look = Look::default();
        let mut m = long();
        m.key(Key::plain(KeyCode::Char('/')), &look);
        assert_eq!(m.key(Key::plain(KeyCode::Char('2')), &look), Step::Redraw);
        assert_eq!(m.key(Key::plain(KeyCode::Char('c')), &look), Step::Redraw);
        assert_eq!(m.filter.typed(), "2c");
        let mut m = long();
        m.key(Key::plain(KeyCode::Char('/')), &look);
        typed(&mut m, "co", &look);
        assert_eq!(m.shown, vec![1], "c typed rather than taking Copy");
    }

    #[test]
    fn backspace_to_empty_and_esc_show_every_option_and_a_second_esc_goes_back() {
        let look = Look::default();
        let mut m = long();
        m.key(Key::plain(KeyCode::Char('/')), &look);
        typed(&mut m, "x", &look);
        m.key(Key::plain(KeyCode::Backspace), &look);
        assert!(!m.filter.is_open());
        assert_eq!(m.shown.len(), 6);
        m.key(Key::plain(KeyCode::Char('/')), &look);
        typed(&mut m, "land", &look);
        assert_eq!(m.key(Key::plain(KeyCode::Esc), &look), Step::Redraw);
        assert_eq!(m.shown.len(), 6, "every option again");
        assert_eq!(
            m.key(Key::plain(KeyCode::Esc), &look),
            Step::Close(Outcome::Dismissed)
        );
    }

    #[test]
    fn with_nothing_matching_it_says_so_and_enter_does_nothing() {
        let look = Look::default();
        let mut m = long();
        m.key(Key::plain(KeyCode::Char('/')), &look);
        typed(&mut m, "zzz", &look);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        m.draw(&mut buf, &look);
        assert!(screen(&buf).iter().any(|l| l.contains("No option matches")));
        assert_eq!(m.key(Key::plain(KeyCode::Enter), &look), Step::Same);
    }

    #[test]
    fn searching_keeps_the_whole_text_above_the_options() {
        let look = Look::default();
        let options = (0..15)
            .map(|i| MenuOption::new(format!("Option {i}")))
            .collect();
        let mut m = Menu::new("Tab", options).body("Bash\ngit push");
        m.key(Key::plain(KeyCode::Char('/')), &look);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        m.draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(s.iter().any(|l| l.contains(" Bash")), "{s:#?}");
        assert!(s.iter().any(|l| l.contains(" git push")), "{s:#?}");
        assert!(s.iter().any(|l| l.contains("› Option 0")), "{s:#?}");
        let closed = Menu::new(
            "Tab",
            (0..15).map(|i| MenuOption::new(format!("{i}"))).collect(),
        )
        .body("Bash");
        let mut open = Menu::new(
            "Tab",
            (0..15).map(|i| MenuOption::new(format!("{i}"))).collect(),
        )
        .body("Bash");
        open.key(Key::plain(KeyCode::Char('/')), &look);
        let mut closed = closed;
        closed.draw(&mut buf, &look);
        open.draw(&mut buf, &look);
        assert_eq!(
            closed.drawn.unwrap().inner.width,
            open.drawn.unwrap().inner.width,
            "as wide searching, so the text wraps the same"
        );
        let mut plain = Menu::of("Actions", &["Open", "Close"]);
        let mut buf = Buffer::empty(Rect::new(0, 0, 120, 24));
        plain.draw(&mut buf, &look);
        let closed = plain.drawn.clone().unwrap().inner.width;
        plain.key(Key::plain(KeyCode::Char('/')), &look);
        plain.draw(&mut buf, &look);
        assert_eq!(plain.drawn.unwrap().inner.width, closed, "with no text too");
    }

    #[test]
    fn a_long_text_leaves_a_searched_match_in_view() {
        let look = Look::default();
        let body = (0..30)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut m = Menu::of("Title", &["Copy it", "Close"]).body(body);
        m.key(Key::plain(KeyCode::Char('/')), &look);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        m.draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(s.iter().any(|l| l.contains("› Copy it")), "{s:#?}");
    }

    #[test]
    fn a_paste_on_two_lines_searches_two_words() {
        let look = Look::default();
        let mut m = long();
        m.key(Key::plain(KeyCode::Char('/')), &look);
        m.paste("plan\nlanding", &look);
        assert_eq!(m.shown, vec![5]);
    }

    #[test]
    fn a_long_menu_says_it_searches() {
        let look = Look::default();
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        long().draw(&mut buf, &look);
        assert!(screen(&buf).iter().any(|l| l.contains("/ search")));
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        menu().draw(&mut buf, &look);
        assert!(!screen(&buf).iter().any(|l| l.contains("/ search")));
    }

    #[test]
    fn a_click_while_searching_takes_the_match_under_it() {
        let look = Look::default();
        let mut m = long();
        m.key(Key::plain(KeyCode::Char('/')), &look);
        typed(&mut m, "plan", &look);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        m.draw(&mut buf, &look);
        let s = screen(&buf);
        let row = s
            .iter()
            .position(|l| l.contains("Plan the landing"))
            .unwrap() as u16;
        let d = m.drawn.clone().unwrap();
        let click = Mouse {
            kind: MouseKind::Press,
            button: MouseButton::Left,
            col: d.inner.x + 4,
            row,
            mods: Mods::NONE,
        };
        assert_eq!(m.mouse(click, &look), Step::Close(Outcome::Chose(5)));
    }

    #[test]
    fn an_options_own_key_never_takes_one_the_menu_moves_with_nor_the_wheel_without_clicks() {
        let look = Look::default();
        let mut m = Menu::new(
            "Event",
            vec![
                MenuOption::new("Open it").key('o'),
                MenuOption::new("Join its call").key('j'),
                MenuOption::new("Read AB-1 here").key('1'),
            ],
        );
        assert_eq!(m.key(Key::plain(KeyCode::Char('j')), &look), Step::Redraw);
        assert_eq!(m.cursor(), 1, "j moves rather than joining");
        assert_eq!(
            m.key(Key::plain(KeyCode::Char('1')), &look),
            Step::Close(Outcome::Chose(0)),
            "a number is the option's place"
        );
        let mut m = menu();
        let wheel = Mouse {
            kind: MouseKind::Press,
            button: MouseButton::WheelDown,
            col: 0,
            row: 0,
            mods: Mods::NONE,
        };
        m.draw(&mut Buffer::empty(Rect::new(0, 0, 80, 20)), &look);
        assert_eq!(m.mouse(wheel, &look), Step::Redraw);
    }

    #[test]
    fn a_wide_screens_menu_is_at_most_72_columns_its_long_option_cut() {
        let look = Look::default();
        let long = "Skip the next item: ".to_string() + &"a very long item ".repeat(12);
        let mut m = Menu::new(
            "Working Work",
            vec![
                MenuOption::new("Pause").key('p'),
                MenuOption::new(long).key('s'),
            ],
        );
        let mut buf = Buffer::empty(Rect::new(0, 0, 200, 30));
        m.draw(&mut buf, &look);
        let d = m.drawn.clone().unwrap();
        assert_eq!(d.outer.width, 72);
        let s = screen(&buf);
        let row = s.iter().find(|l| l.contains("Skip the next")).unwrap();
        assert!(row.contains("…  s  │"), "{row}");
        // Two thirds of a narrower screen, never narrower than its title.
        let mut buf = Buffer::empty(Rect::new(0, 0, 90, 30));
        m.draw(&mut buf, &look);
        assert_eq!(m.drawn.clone().unwrap().outer.width, 60);
        let mut titled = Menu::new("T".repeat(70), vec![MenuOption::new("x".repeat(200))]);
        titled.draw(&mut buf, &look);
        assert_eq!(titled.drawn.clone().unwrap().outer.width, 78);
    }

    #[test]
    fn easy_modes_close_button_is_a_tab_stop() {
        let look = Look {
            close: true,
            ..Look::default()
        };
        let mut m = menu().at(2);
        m.key(Key::plain(KeyCode::Tab), &look);
        assert_eq!(m.cursor(), 3);
        assert_eq!(
            m.key(Key::plain(KeyCode::Enter), &look),
            Step::Close(Outcome::Dismissed)
        );
    }

    #[test]
    fn it_draws_the_chosen_option_on_the_highlight_and_takes_clicks() {
        let look = Look::default();
        let mut m = menu().body("A tab with a PR.");
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 20));
        m.draw(&mut buf, &look);
        let s = screen(&buf);
        assert!(s.iter().any(|l| l.contains("What now?")));
        assert!(s.iter().any(|l| l.contains(" A tab with a PR.")));
        let row = s.iter().position(|l| l.contains("› Open it")).unwrap() as u16;
        let d = m.drawn.clone().unwrap();
        assert_eq!(buf[(d.inner.right() - 1, row)].bg, look.theme.highlight);
        assert!(s[row as usize + 1].contains("Copy its link"));
        let at = |kind, button, col, row| Mouse {
            kind,
            button,
            col,
            row,
            mods: Mods::NONE,
        };
        assert_eq!(
            m.mouse(
                at(MouseKind::Move, MouseButton::None, d.inner.x + 4, row + 2),
                &look
            ),
            Step::Redraw
        );
        assert_eq!(m.cursor(), 2, "the mouse moves the cursor");
        assert_eq!(
            m.mouse(
                at(MouseKind::Press, MouseButton::Left, d.inner.x + 4, row + 1),
                &look
            ),
            Step::Close(Outcome::Chose(1))
        );
        assert_eq!(
            m.mouse(at(MouseKind::Press, MouseButton::Left, 0, 0), &look),
            Step::Close(Outcome::Dismissed)
        );
    }
}
