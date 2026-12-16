//! What the diff draws around its change: its header and its own settings
//! view when it runs alone (`switchboard-diff`), and its menu. New with the
//! diff as an app of its own, as boards 119 and 120 draw them; in the
//! workspace the tab's header is the workspace's and the diff's options are
//! rows of Settings, so the view and the header are left out and the menu
//! points there.
//!
//! The settings view takes the diff's place under the header (M-m, the
//! menu's first option, or the Settings button of the row at the bottom):
//! each of the diff's own options a row with its name, a "changed" chip,
//! its key and whether it is on, the chosen one opened to its whole
//! description and its default, as Switchboard's Settings rows draw them,
//! from the one declaration both read (the diff's manifest). Enter, Space
//! or a click on the chosen row turns it on or off, written to the settings
//! file at once (`host::write_setting`) and followed at once
//! (`settings_changed`).

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line as Spans, Span};
use serde_json::Value;
use switchboard_plugin_api::{Scope, Setting};
use switchboard_ui::draw::{cut, put_line, width, wrap};
use switchboard_ui::input::{Key, Mouse};
use switchboard_ui::kit::{self, Surface, Tone, nav};
use switchboard_ui::{Menu, MenuOption, Outcome, Overlay, Step};

use super::{Act, App, BUTTONS, Button, Focus, Options, Press, Telling};
use crate::tell::Teller;
use crate::{host, settings, util};

/// The program's name, as its header and settings view give it.
const APP: &str = "switchboard-diff";

/// The widest a description wraps, however wide the screen.
const TEXT_MAX: usize = 100;

/// The settings view while it is open: the chosen row and the first line
/// on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct View {
    at: usize,
    top: usize,
}

/// What the menu's options do, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    /// The diff's own settings view, alone.
    Settings,
    /// Mission control's Settings, in the workspace.
    WorkspaceSettings,
    /// One of the row's buttons, by its place in `BUTTONS`.
    Keys(usize),
    /// The Story view or the Diff view, with a story told.
    Mode(super::Mode),
    /// The test covering what the menu was opened on (`App::test_to`).
    GoTest,
    /// The file list's width you gave it forgotten (width.rs).
    DefaultWidth,
    /// The story forgotten and told again, by the model the setting
    /// names now.
    TellAgain,
    /// The tab's Claude sent to run the change, and the images of one of
    /// its runs shown, by their places (runs.rs).
    RunIt,
    Images {
        run: usize,
        pair: usize,
    },
    /// The change a menu was opened on in the column, shown in Diff.
    InFiles,
    /// Its place copied as path:line.
    CopyPlace,
    /// The workspace's picker of the tab's PRs (`press tab-prs`).
    TabPrs,
    /// A place gd's or gr's picker lists, by its place in `App::picks`.
    Go(usize),
    /// Where the name under the cursor is defined (^], gd), and its uses
    /// (gr).
    Definition,
    Uses,
    /// The cursor's place (the lines selected) copied as path:line, a
    /// link to it on GitHub, and the story as Markdown.
    CopyPath,
    CopyLink,
    CopyStory,
    /// In a commit of the history, the next commit and the one before.
    Commit(i32),
    /// A row of the box of every key, which only closes it.
    Nothing,
    /// An answer to the standalone diff's question before it looks for
    /// habits (question.rs).
    Habits(super::question::Said),
    /// What M-c pastes into the tab's Claude, pasted from a menu.
    Claude,
    /// The text a drag or `v` selected, copied (the selection's menu).
    CopySelected,
    /// The fold a side's line was opened from, closed again (zc).
    CloseFold,
}

/// The menus' option that does what M-c does.
pub(super) const PASTE: &str = "Paste into Claude's prompt";

/// The diff's menu, and what each of its options does.
pub(super) struct Open {
    pub(super) menu: Menu,
    choices: Vec<Choice>,
    /// The look it opened with, read once: drawing reads no settings.
    look: switchboard_ui::Look,
    /// The selection's menu, whose closing unanswered lets it go.
    of_selection: bool,
}

impl Open {
    /// Whether it is the question before a look for habits.
    pub(super) fn asks_habits(&self) -> bool {
        matches!(self.choices.first(), Some(Choice::Habits(_)))
    }
}

impl App {
    // ── The header and the row of buttons ───────────────────────────────────

    /// Whether the screen's first row is the diff's own header: alone,
    /// where no workspace heads its tab. A commit of the history is drawn
    /// under the header of the diff it was opened from.
    pub(super) fn has_header(&self) -> bool {
        self.opts.alone && !self.in_history
    }

    /// Whether the screen's last row is the row of buttons: in easy mode,
    /// and always alone, where its Settings button is how a click reaches
    /// the settings view.
    pub(super) fn has_buttons(&self) -> bool {
        // A commit of the history is drawn under the branch's own row.
        (self.opts.easy || self.opts.alone) && !self.in_history
    }

    /// The row's buttons in its order: each of `BUTTONS`, and alone a
    /// Settings button before Close.
    pub(super) fn bar_buttons(&self) -> Vec<(Button, &'static str)> {
        let mut bar: Vec<(Button, &'static str)> = BUTTONS
            .iter()
            .enumerate()
            .map(|(i, (label, _))| (Button::Bar(i), *label))
            .collect();
        // With no change on the screen (nothing to show, one that couldn't
        // be read, one being read, or the story's cover over it), only
        // what works there: Close, and Settings.
        let covered = self.cover.is_some() && self.telling == Telling::Waiting;
        let no_change = self.nothing.is_some() || self.failed.is_some() || self.loading.is_some();
        if no_change || covered {
            bar.drain(..bar.len().saturating_sub(1));
        }
        // A commit of the history doesn't change: no Refresh.
        if self.history.is_some() || self.in_history {
            bar.retain(|(b, _)| match b {
                Button::Bar(i) => BUTTONS.get(*i).map(|(_, p)| *p) != Some(Press::Refresh),
                _ => true,
            });
        }
        if self.opts.alone {
            let before_close = bar.len().saturating_sub(1);
            bar.insert(before_close, (Button::Settings, "Settings"));
        }
        bar
    }

    /// The header, alone: the app's name, the repository and what the
    /// branch is compared with, and at the right end its version.
    pub(super) fn draw_header(&self, buf: &mut Buffer) {
        let theme = self.theme();
        let cols = buf.area.width as usize;
        let fill = Style::new().bg(Surface::Panel.color(&theme));
        for x in 0..buf.area.width {
            buf[(x, 0)].reset();
            buf[(x, 0)].set_style(fill);
        }
        let right = env!("CARGO_PKG_VERSION").to_string();
        let mut left = vec![Span::styled(format!(" {APP}"), Tone::Text.bold(&theme))];
        if let Some(change) = &self.change {
            // The working tree's changes have no base to name.
            let against = if change.working() {
                "the working tree's changes".to_string()
            } else {
                change.against()
            };
            left.push(Span::styled(
                format!("   {} · {against}", self.top_shown),
                Tone::Dim.style(&theme),
            ));
        }
        let room = cols.saturating_sub(width(&right) + 3);
        let mut line = kit::fit(left, room, Style::new());
        line.push(Span::raw(
            " ".repeat(cols.saturating_sub(room + width(&right) + 1)),
        ));
        line.push(Span::styled(right, Tone::Dim.style(&theme)));
        let line: Vec<Span<'static>> = line
            .into_iter()
            .map(|s| {
                let style = s.style.bg(Surface::Panel.color(&theme));
                Span::styled(s.content, style)
            })
            .collect();
        put_line(buf, 0, 0, buf.area.width, &Spans::from(line));
    }

    // ── The settings view ───────────────────────────────────────────────────

    /// Whether the settings view is open.
    pub fn in_settings(&self) -> bool {
        self.settings.is_some()
    }

    /// M-m, the menu's Settings, or the Settings button: the view opened in
    /// the diff's place, or closed back to the diff. Only alone.
    pub(super) fn toggle_settings(&mut self) {
        if !self.opts.alone {
            return;
        }
        // From a commit of the history, the view is the branch's diff's.
        if self.in_history {
            self.wants = Some(super::Wants::Settings);
            return;
        }
        // A selection of the diff's text ends: its keys (Esc, y) are the
        // view's while it is open.
        self.selection = None;
        self.visual = None;
        self.list_visual = None;
        self.settings = match self.settings {
            Some(_) => None,
            None => {
                // The settings as the file has them now, changed since the
                // diff opened included (in Switchboard, or another diff),
                // which the diff then follows too.
                host::reread_settings();
                let before = self.opts;
                self.opts = self.opts.read_again();
                self.settings_changed(before);
                // The file named as the view opens, not as it draws.
                self.settings_path = host::settings_file();
                self.settings_shown = util::tilde(&self.settings_path);
                Some(View::default())
            }
        };
        self.close_menu();
        self.filtering = false;
        self.pending = None;
    }

    /// The view's rows: the diff's options that are its own alone as in the
    /// workspace.
    pub(super) fn settings_rows(&self) -> Vec<Setting> {
        let manifest = crate::manifest();
        let of = |scope: Scope| {
            manifest
                .settings
                .iter()
                .filter(move |s| s.scope == scope)
                .cloned()
        };
        of(Scope::Both).chain(of(Scope::Alone)).collect()
    }

    /// How many of the view's options differ from their defaults.
    fn changed_settings(&self) -> usize {
        self.settings_rows()
            .iter()
            .filter(|s| settings::value(&s.key).is_some_and(|v| v != s.default))
            .count()
    }

    pub(super) fn settings_key(&mut self, key: KeyEvent) -> Act {
        let Some(view) = self.settings else {
            return Act::Same;
        };
        let last = self.settings_rows().len().saturating_sub(1);
        let at = match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.settings = None;
                return Act::Redraw;
            }
            _ if let Some(by) = Key::of_crossterm(&key)
                .and_then(nav::step)
                .and_then(|m| m.along(1)) =>
            {
                view.at.saturating_add_signed(by).min(last)
            }
            // Tab and Shift-Tab reach each row in turn, coming round.
            KeyCode::Tab => (view.at + 1) % (last + 1),
            KeyCode::BackTab => (view.at + last) % (last + 1),
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.take_setting(view.at);
                return Act::Redraw;
            }
            _ => return Act::Same,
        };
        self.settings = Some(View { at, ..view });
        Act::Redraw
    }

    /// The mouse in the settings view: a click on a row chooses it, one on
    /// the chosen row takes it, the wheel moves through the rows.
    pub(super) fn settings_mouse(&mut self, m: MouseEvent, hit: Option<Button>) -> Act {
        let Some(view) = self.settings else {
            return Act::Same;
        };
        let last = self.settings_rows().len().saturating_sub(1);
        match (m.kind, hit) {
            (MouseEventKind::ScrollDown, _) => {
                self.settings = Some(View {
                    at: (view.at + 1).min(last),
                    ..view
                });
            }
            (MouseEventKind::ScrollUp, _) => {
                self.settings = Some(View {
                    at: view.at.saturating_sub(1),
                    ..view
                });
            }
            (MouseEventKind::Down(MouseButton::Left), Some(Button::Option(i))) if i == view.at => {
                self.take_setting(i);
            }
            (MouseEventKind::Down(MouseButton::Left), Some(Button::Option(i))) => {
                self.settings = Some(View { at: i, ..view });
            }
            (MouseEventKind::Down(MouseButton::Left), Some(button)) => return self.press(button),
            _ => return Act::Same,
        }
        Act::Redraw
    }

    /// Enter on a row: an option turned on or off, kept in the settings
    /// file and followed at once.
    fn take_setting(&mut self, at: usize) {
        let Some(setting) = self.settings_rows().get(at).cloned() else {
            return;
        };
        {
            let on = settings::value(&setting.key).unwrap_or(setting.default.clone())
                == Value::Bool(true);
            // Into the file the view names; one moved since (your files
            // kept in a repository, turned on meanwhile) is named anew
            // and the change asked for again.
            if host::settings_file() != self.settings_path {
                host::reread_settings();
                self.settings_path = host::settings_file();
                self.settings_shown = util::tilde(&self.settings_path);
                // The settings read from there are followed at once.
                let before = self.opts;
                self.opts = self.opts.read_again();
                self.settings_changed(before);
                self.say("Your settings are kept elsewhere now: the view shows them from there.");
                return;
            }
            match host::write_setting_at(&self.settings_path, &setting.key, Value::Bool(!on)) {
                Ok(()) => {
                    let before = self.opts;
                    self.opts = self.opts.read_again();
                    self.settings_changed(before);
                }
                Err(why) => self.say(why),
            }
        }
    }

    /// The options changed, from `before`: the diff follows them at once.
    /// A change to the story drops the story told and one being told, and
    /// asks again for what is now on; the rest only draw anew.
    pub(super) fn settings_changed(&mut self, before: Options) {
        let now = self.opts;
        if now == before {
            return;
        }
        // A commit of the history was opened with the options before: back
        // to the whole branch, which follows the new ones.
        self.leave_history();
        self.lines.clear();
        // The Story view's column too, which draws the notes.
        self.relay();
        // With no change on the screen (nothing to show, or one that
        // couldn't be read), nothing is asked of the one read before.
        // Nor while the change is read anew, which asks for its own story
        // and order once it is read.
        if self.nothing.is_some() || self.failed.is_some() || self.loading.is_some() {
            return;
        }
        if now.story != before.story {
            self.stop_story();
            self.show_story(None);
            self.ask_story(false);
            self.sort();
            if !self.moved {
                self.pick_first();
            }
        }
    }

    /// The story told, and one being told, dropped.
    fn stop_story(&mut self) {
        if self.telling == Telling::Waiting {
            self.teller.stop();
            self.teller = Teller::default();
        }
        self.telling = Telling::Off;
        self.cover = None;
        self.covered = false;
        self.progress = None;
        self.story_key = None;
        self.smart.clear();
        self.asked_order = false;
        self.told = None;
        self.story = None;
    }

    /// The view's lines, `cols` wide, each with the row it belongs to (for
    /// its clicks), the chosen row's on the Chosen surface.
    fn settings_lines(&self, cols: usize, at: usize) -> Vec<(Option<usize>, Vec<Span<'static>>)> {
        let theme = self.theme();
        let dim = Tone::Dim.style(&theme);
        let rows = self.settings_rows();
        let mut lines: Vec<(Option<usize>, Vec<Span<'static>>)> = Vec::new();
        let text = |t: String, style: Style| vec![Span::raw("  "), Span::styled(t, style)];
        lines.push((None, Vec::new()));
        lines.push((None, text("Settings".into(), Tone::Text.bold(&theme))));
        let changed = match self.changed_settings() {
            0 => "none changed".to_string(),
            n => format!("{n} changed from its default"),
        };
        lines.push((
            None,
            text(
                format!(
                    "{APP} {} · {} · {changed}",
                    env!("CARGO_PKG_VERSION"),
                    self.settings_shown
                ),
                dim,
            ),
        ));
        lines.push((None, vec![kit::rule(cols, &theme)]));
        let wide = cols.saturating_sub(6).min(TEXT_MAX);
        for (i, row) in rows.iter().enumerate() {
            if i == 0 {
                lines.push((None, Vec::new()));
                let mut label = vec![Span::raw(" ")];
                label.extend(kit::label(
                    "Options",
                    Tone::Dim,
                    Some(rows.len()),
                    cols.saturating_sub(2),
                    &theme,
                ));
                lines.push((None, label));
            }
            let chosen = i == at;
            let lit = self.hover == Some(Button::Option(i));
            let (mut left, right, about, under) = {
                let s = row;
                let value = settings::value(&s.key).unwrap_or(s.default.clone());
                let on = value == Value::Bool(true);
                let mut left = vec![Span::styled(s.label.clone(), Tone::Text.bold(&theme))];
                if value != s.default {
                    left.push(Span::raw(" "));
                    left.extend(kit::chip("changed", Tone::Needs, false, &theme));
                }
                let mut right = vec![Span::styled(format!("{}  ", s.key), dim)];
                right.extend(kit::switch_chip(
                    if on { "on " } else { "off" },
                    on,
                    lit,
                    false,
                    &theme,
                ));
                let default = if s.default == Value::Bool(true) {
                    "on"
                } else {
                    "off"
                };
                let under = vec![
                    Span::styled("default ", dim),
                    Span::styled(default, Tone::Text.style(&theme)),
                    Span::styled("  ·  Enter: on or off, or back to the default", dim),
                ];
                (left, right, s.description.clone(), under)
            };
            let room = cols.saturating_sub(kit::spans_width(&right) + 3);
            left.insert(0, Span::raw(" "));
            let mut name = kit::fit(left, room, Style::new());
            name.extend(right);
            lines.push((Some(i), kit::row(name, cols, chosen, &theme)));
            let about_lines = if chosen {
                let mut all = wrap(&about, wide);
                all.push(String::new());
                all
            } else {
                vec![cut(&about, wide)]
            };
            for (n, about_line) in about_lines.iter().enumerate() {
                let last = chosen && n + 1 == about_lines.len();
                let mut spans = vec![Span::raw("   ")];
                if last {
                    spans.extend(under.clone());
                } else {
                    spans.push(Span::styled(about_line.clone(), dim));
                }
                let line = if chosen {
                    kit::row(spans, cols, false, &theme)
                        .into_iter()
                        .map(|s| {
                            let style = s.style.bg(Surface::Chosen.color(&theme));
                            Span::styled(s.content, style)
                        })
                        .collect()
                } else {
                    kit::row(spans, cols, false, &theme)
                };
                lines.push((Some(i), line));
            }
            if chosen {
                lines.push((None, Vec::new()));
            }
        }
        lines
    }

    /// The settings view, in the diff's place over the row of buttons.
    pub(super) fn draw_settings(&mut self, buf: &mut Buffer) {
        let Some(mut view) = self.settings else {
            return;
        };
        let cols = self.cols as usize;
        let height = self.rows as usize;
        let rows = self.settings_rows().len();
        view.at = view.at.min(rows.saturating_sub(1));
        let lines = self.settings_lines(cols, view.at);
        // The chosen row stays in sight, with its description.
        let first = lines.iter().position(|(row, _)| *row == Some(view.at));
        let last = lines.iter().rposition(|(row, _)| *row == Some(view.at));
        if let (Some(first), Some(last)) = (first, last) {
            if last >= view.top + height {
                view.top = last + 1 - height;
            }
            // Its section's label with it, when it is the section's first.
            let lead = if view.at == 0 { 0 } else { first };
            view.top = view.top.min(lead);
        }
        view.top = view.top.min(lines.len().saturating_sub(height));
        self.settings = Some(view);
        for (y, (row, line)) in lines.iter().skip(view.top).take(height).enumerate() {
            put_line(buf, 0, y as u16, self.cols, &Spans::from(line.clone()));
            if let Some(i) = row {
                self.buttons
                    .push((Button::Option(*i), Rect::new(0, y as u16, self.cols, 1)));
            }
        }
    }

    // ── The menu ────────────────────────────────────────────────────────────

    /// `m` in the file list, or a right click: the diff's menu, Settings
    /// first, then what the row's buttons do. Alone, Settings opens the
    /// diff's own view; in the workspace it says where they are and opens
    /// mission control's Settings.
    pub(super) fn open_menu(&mut self, near: Option<(u16, u16)>) {
        self.drop_pending_yank();
        // The first key of a pair typed before it isn't waited on, and a
        // selection of the diff's text ends: the keys are the menu's.
        // The lines selected stay, for the copies of their place.
        self.pending = None;
        self.selection = None;
        self.count = None;
        self.switching = None;
        let (choices, options): (Vec<Choice>, Vec<MenuOption>) = self
            .menu_choices()
            .into_iter()
            .map(|(choice, label)| (choice, MenuOption::new(&label)))
            .unzip();
        let shown = choices
            .iter()
            .position(|c| *c == Choice::Mode(self.mode))
            .unwrap_or(0);
        let mut menu = Menu::new("Diff", options).at(shown);
        // Beside the click.
        if let Some(at) = near {
            menu.open_near(at);
        }
        let mut look = switchboard_ui::Look::read();
        look.theme = self.theme();
        self.menu = Some(Open {
            menu,
            choices,
            look,
            of_selection: false,
        });
    }

    /// The diff's menu as it would open now, each option's choice and its
    /// words, in its order: what `m` opens, and what M-p lists of it
    /// (palette.rs).
    pub(super) fn menu_choices(&mut self) -> Vec<(Choice, String)> {
        let mut choices = Vec::new();
        let mut options = Vec::new();
        // With a story told, its two views first, the one shown chosen
        // as the menu opens.
        if self.has_story_view() {
            for (label, mode) in self.views() {
                choices.push(Choice::Mode(mode));
                options.push(MenuOption::new(label));
            }
        }
        // Over a chapter of the outline, a file of the list or a hunk of a
        // side that a test covers, its test.
        self.test_to = self.test_here();
        if self.test_to.is_some() {
            choices.push(Choice::GoTest);
            options.push(MenuOption::new("Go to its test"));
        }
        // In a side of the diff and the Story view's column, the name
        // under the cursor's definition and uses.
        if self.focus != Focus::List {
            choices.extend([Choice::Definition, Choice::Uses]);
            options.extend([
                MenuOption::new("Go to its definition"),
                MenuOption::new("List its uses"),
            ]);
        }
        // Only a story told, never the page of what isn't committed yet
        // drawn without asking.
        if self.told.is_some() && !self.in_history && self.telling != super::Telling::Waiting {
            choices.push(Choice::TellAgain);
            options.push(MenuOption::new("Tell it again"));
        }
        for (choice, label) in self.runs_options() {
            choices.push(choice);
            options.push(MenuOption::new(&label));
        }
        choices.push(if self.opts.alone {
            Choice::Settings
        } else {
            Choice::WorkspaceSettings
        });
        options.push(MenuOption::new(if self.opts.alone {
            "Settings"
        } else {
            "Settings are in Switchboard's Settings (Diff)"
        }));
        for (i, (label, press)) in BUTTONS.iter().enumerate() {
            // In a commit of the history, which doesn't change, no Refresh;
            // the link is among the copies.
            if (*press == Press::Refresh && self.in_history) || *press == Press::CopyLink {
                continue;
            }
            choices.push(Choice::Keys(i));
            options.push(MenuOption::new(*label));
        }
        // The copies: the place, in the Diff view, a link to it, and the
        // story once told.
        if !self.on_story() && self.current().is_some() {
            choices.extend([Choice::CopyPath, Choice::CopyLink]);
            options.extend([
                MenuOption::new("Copy path:line"),
                MenuOption::new("Copy a link on GitHub"),
            ]);
        } else if self.on_story() && self.focus != Focus::List {
            choices.push(Choice::CopyPath);
            options.push(MenuOption::new("Copy path:line"));
        }
        self.claude_option(&mut choices, &mut options);
        // Listed with no story too, where copying says why there is none,
        // since the palette's copy of the story takes this option by its
        // words.
        choices.push(Choice::CopyStory);
        options.push(MenuOption::new("Copy the story as Markdown"));
        if self.in_history {
            choices.extend([Choice::Commit(1), Choice::Commit(-1)]);
            options.extend([
                MenuOption::new("The next commit"),
                MenuOption::new("The commit before"),
            ]);
        } else if self.change.as_ref().is_some_and(|c| !c.working()) {
            // From the whole branch, its first commit or its last.
            choices.extend([Choice::Commit(1), Choice::Commit(-1)]);
            options.extend([
                MenuOption::new("The branch's first commit"),
                MenuOption::new("The branch's last commit"),
            ]);
        }
        if self.several {
            choices.push(Choice::TabPrs);
            options.push(MenuOption::new("Show another of this tab's PRs"));
        }
        if self.offers_default_width() {
            choices.push(Choice::DefaultWidth);
            options.push(MenuOption::new("Use the file list's default width"));
        }
        choices
            .into_iter()
            .zip(options.iter().map(|o| o.label.clone()))
            .collect()
    }

    /// The menu of a change in the Story view's column, beside a click
    /// or in the middle: its test gone to, shown in Diff, or its place
    /// copied.
    pub(super) fn open_line_menu(&mut self, near: Option<(u16, u16)>) {
        self.pending = None;
        self.selection = None;
        let title = match &self.reader.target {
            Some(
                super::reading::Does::File { path, .. } | super::reading::Does::Change { path, .. },
            ) => path.clone(),
            _ => return,
        };
        let mut choices = Vec::new();
        let mut options = Vec::new();
        self.test_to = self.target_test();
        if self.test_to.is_some() {
            choices.push(Choice::GoTest);
            options.push(MenuOption::new("Go to its test"));
        }
        choices.extend([Choice::InFiles, Choice::CopyPlace]);
        options.extend([
            MenuOption::new("Show it in Diff"),
            MenuOption::new("Copy its place (path:line)"),
        ]);
        self.claude_option(&mut choices, &mut options);
        self.open_titled(&title, near, choices, options);
    }

    /// The menu of a line of a side of the Diff view, Enter's and a right
    /// click's, titled with its place: its test gone to, its place or a
    /// link to it copied, and what M-c pastes. With no line under the
    /// cursor, the view's menu.
    pub(super) fn open_side_menu(&mut self, near: Option<(u16, u16)>) {
        let new_side = self.focus == Focus::New;
        // A row where this side shows no line (the gap facing the other
        // side's) has no menu of its own.
        let cur = self.cur;
        let shows = matches!(self.screen_lines().get(cur), Some(super::Line::Pair { old, new, .. })
            if matches!(if new_side { new } else { old }, super::Cell::Text { .. }));
        let (true, Some(line), Some(entry)) =
            (shows, self.line_under(new_side), self.current().cloned())
        else {
            return self.open_menu(near);
        };
        self.pending = None;
        self.selection = None;
        self.count = None;
        let path = if new_side { &entry.path } else { entry.old() };
        let title = format!("{path}:{line}");
        let mut choices = Vec::new();
        let mut options = Vec::new();
        self.test_to = self.test_here();
        if self.test_to.is_some() {
            choices.push(Choice::GoTest);
            options.push(MenuOption::new("Go to its test"));
        }
        choices.extend([Choice::CopyPath, Choice::CopyLink]);
        options.extend([
            MenuOption::new("Copy its place (path:line)"),
            MenuOption::new("Copy a link on GitHub"),
        ]);
        if self.fold_at_cursor().is_some() {
            choices.push(Choice::CloseFold);
            options.push(MenuOption::new("Close its fold").aside("zc"));
        }
        self.claude_option(&mut choices, &mut options);
        self.open_titled(&title, near, choices, options);
    }

    /// A right click on what a drag or `v` selected: copying it, and what
    /// M-c pastes for its lines. The selection stays while the menu is up.
    pub(super) fn open_selection_menu(&mut self, near: Option<(u16, u16)>) {
        self.pending = None;
        self.count = None;
        let mut choices = vec![Choice::CopySelected];
        let mut options = vec![MenuOption::new("Copy")];
        // A side's lines, also their place and a link to them.
        if self.selection_in_a_side() {
            choices.extend([Choice::CopyPath, Choice::CopyLink]);
            options.extend([
                MenuOption::new("Copy its place (path:line)"),
                MenuOption::new("Copy a link on GitHub"),
            ]);
        }
        // Only what M-c can name: a side's or the column's lines, the
        // list's files.
        if self.selection_names_lines() {
            self.claude_option(&mut choices, &mut options);
        }
        self.open_titled("Selection", near, choices, options);
        if let Some(open) = &mut self.menu {
            open.of_selection = true;
        }
    }

    /// Paste into Claude's prompt, with M-c beside it, while the diff runs
    /// in the workspace, which has the tab's Claude.
    fn claude_option(&self, choices: &mut Vec<Choice>, options: &mut Vec<MenuOption>) {
        if self.opts.server {
            choices.push(Choice::Claude);
            options.push(MenuOption::new(PASTE).aside("M-c"));
        }
    }

    /// A menu of `choices` titled `title`, beside a click or in the middle.
    pub(super) fn open_titled(
        &mut self,
        title: &str,
        near: Option<(u16, u16)>,
        choices: Vec<Choice>,
        options: Vec<MenuOption>,
    ) {
        self.drop_pending_yank();
        let mut menu = Menu::new(title, options);
        if let Some(at) = near {
            menu.open_near(at);
        }
        let mut look = switchboard_ui::Look::read();
        look.theme = self.theme();
        self.menu = Some(Open {
            menu,
            choices,
            look,
            of_selection: false,
        });
    }

    /// A box of choices (gd's and gr's pickers), in the middle.
    pub(super) fn open_box(&mut self, menu: Menu, choices: Vec<Choice>) {
        let mut look = switchboard_ui::Look::read();
        look.theme = self.theme();
        self.menu = Some(Open {
            menu,
            choices,
            look,
            of_selection: false,
        });
    }

    pub(super) fn draw_menu(&mut self, buf: &mut Buffer) {
        if let Some(Open { menu, look, .. }) = &mut self.menu {
            menu.draw(buf, look);
        }
    }

    pub(super) fn menu_key(&mut self, key: KeyEvent) -> Act {
        let (Some(Open { menu, look, .. }), Some(key)) = (&mut self.menu, Key::of_crossterm(&key))
        else {
            return Act::Same;
        };
        let step = menu.key(key, look);
        self.menu_step(step)
    }

    /// Text pasted while the menu is up: into its search.
    pub(super) fn menu_paste(&mut self, text: &str) -> Act {
        let Some(Open { menu, look, .. }) = &mut self.menu else {
            return Act::Same;
        };
        let step = menu.paste(text, look);
        self.menu_step(step)
    }

    /// The pointer's shape over the menu while it is up: a hand on its
    /// options, the arrow elsewhere, where a click closes it.
    pub(super) fn menu_pointer(&self, x: u16, y: u16) -> Option<switchboard_ui::pointer::Pointer> {
        use switchboard_ui::overlay::Overlay;
        let Open { menu, look, .. } = self.menu.as_ref()?;
        menu.pointer(x, y, look)
    }

    pub(super) fn menu_mouse(&mut self, m: MouseEvent) -> Act {
        let Some(Open { menu, look, .. }) = &mut self.menu else {
            return Act::Same;
        };
        let step = menu.mouse(Mouse::of_crossterm(&m), look);
        self.menu_step(step)
    }

    fn menu_step(&mut self, step: Step) -> Act {
        match step {
            Step::Same | Step::Through => Act::Same,
            Step::Redraw => Act::Redraw,
            Step::Close(Outcome::Chose(i)) => {
                let choice = self
                    .menu
                    .take()
                    .and_then(|open| open.choices.get(i).copied());
                self.take_choice(choice)
            }
            Step::Close(_) | Step::Pass => {
                // The question closed unanswered (Esc, a click outside) is
                // a No, as a closed input is; the selection's menu closed
                // so lets the selection go, a drag's or v's, as Esc does.
                if self.menu.as_ref().is_some_and(|open| open.of_selection) {
                    self.let_selection_go();
                }
                self.close_menu();
                Act::Redraw
            }
        }
    }

    pub(super) fn take_choice(&mut self, choice: Option<Choice>) -> Act {
        // From the selection's menu, a drag's lines named as `v`'s are,
        // for this choice alone.
        let dragged = self.selection.is_some()
            && matches!(
                choice,
                Some(Choice::CopyPath | Choice::CopyLink | Choice::Claude)
            );
        if dragged {
            self.selection_to_lines();
        }
        let act = self.take_choice_now(choice);
        if dragged {
            self.let_selection_go();
        }
        act
    }

    /// What a drag or `v` selected let go.
    fn let_selection_go(&mut self) {
        self.selection = None;
        self.visual = None;
        self.list_visual = None;
        self.reader.visual = None;
    }

    fn take_choice_now(&mut self, choice: Option<Choice>) -> Act {
        match choice {
            Some(Choice::Settings) => self.toggle_settings(),
            Some(Choice::Mode(mode)) => self.choose_mode(mode),
            Some(Choice::GoTest) => {
                if let Some(test) = self.test_to.take() {
                    self.go_to_test(test);
                }
            }
            Some(Choice::DefaultWidth) => self.default_width(),
            Some(Choice::TellAgain) => self.tell_again(),
            Some(Choice::RunIt) => self.run_it(),
            Some(Choice::Images { run, pair }) => self.show_images(run, pair),
            Some(Choice::InFiles) => self.show_target(),
            Some(Choice::CopyPlace) => self.copy_target(),
            Some(Choice::Go(i)) => self.go_to_pick(i),
            Some(Choice::WorkspaceSettings) => {
                // Mission control's Settings, where the Diff category holds
                // them; with no server to ask, where they are is said.
                let opened = self.opts.server
                    && host::host()
                        .command(&["press", "settings"])
                        .is_some_and(|(code, ..)| code == 0);
                if !opened {
                    self.say("The diff's settings are in Switchboard's Settings, under Diff.");
                }
            }
            Some(Choice::TabPrs) => {
                let shown = host::host()
                    .command(&["press", "tab-prs"])
                    .is_some_and(|(code, ..)| code == 0);
                if !shown {
                    self.say("Couldn't ask the workspace for this tab's PRs.");
                }
            }
            Some(Choice::Keys(i)) => {
                if let Some((_, press)) = BUTTONS.get(i) {
                    return self.press_bar(*press);
                }
            }
            Some(Choice::Definition) => self.go_to_name(true),
            Some(Choice::Uses) => self.go_to_name(false),
            Some(Choice::CopyPath) if self.on_story() => self.copy_column_place(),
            Some(Choice::CopyPath) => self.copy_path(),
            Some(Choice::CopyLink) => self.copy_link(),
            Some(Choice::CopyStory) => self.copy_story(),
            Some(Choice::Commit(step)) => self.step_commits(step),
            Some(Choice::Habits(said)) => self.answer_habits(said),
            Some(Choice::Claude) => self.paste_into_claude(),
            Some(Choice::CopySelected) => self.copy_selected(),
            Some(Choice::CloseFold) => {
                self.close_fold();
            }
            Some(Choice::Nothing) | None => {}
        }
        Act::Redraw
    }
}

impl Options {
    /// The options as the settings say them now, with what isn't a
    /// setting's kept as it is (whether Haiku, the server and the clipboard
    /// are there, and whether the terminal is light).
    pub(super) fn read_again(self) -> Options {
        Options {
            haiku: self.haiku,
            server: self.server,
            clipboard: self.clipboard,
            alone: self.alone,
            light: self.light,
            ..Options::read()
        }
    }
}

/// A button's label drawn as the kit draws Switchboard's own: bold in the
/// accent on the panel surface between its ends, on the chosen surface
/// under the mouse, dark on the accent while what it opens is in front.
pub(super) fn button(
    label: &str,
    hover: bool,
    lit: bool,
    round: bool,
    theme: &switchboard_ui::Theme,
) -> Vec<Span<'static>> {
    let press = if lit {
        kit::Press::Lit
    } else if hover {
        kit::Press::Hover
    } else {
        kit::Press::Rest
    };
    kit::button(label, None, press, round, theme)
        .into_iter()
        .map(|s| {
            let style = s.style.remove_modifier(Modifier::DIM);
            Span::styled(s.content, style)
        })
        .collect()
}
