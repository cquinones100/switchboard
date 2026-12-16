//! The Story view's chapter "When it runs", as board 228 draws it, right
//! after the case: what the change does when it runs, on the merge base and
//! on the branch (runs.rs reads it). Each run is a box titled with its
//! command, its exit statuses at the edge's right, its why, its output
//! diffed by line as a hunk is, and a line for each pair of images, whose
//! menu shows the two in the side panel (`switchboard look`).
//!
//! The tab's Claude makes the runs (the `behavior-diff` skill), which the
//! menu's "Show what it does when it runs" sends it, so with no tab's
//! Claude, in the diff alone, the option is left out. A thread of its own
//! looks for them while the live diff is open (`Watch`), reading and
//! diffing them there, never on the drawing path, and sends a `Msg::Runs`
//! only when they change. The chapter stays once the branch moves on, said
//! to be out of date, and with nothing run it is one line saying what fills
//! it, with no entry in the outline.
//!
//! It is a section of the column of its own (`RUNS`) rather than one of the
//! story's chapters, whose numbers say which hunks are whose and which is
//! told from the story alone.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratatui::style::Style;
use ratatui::text::Span;
use switchboard_ui::draw::{width, wrap};
use switchboard_ui::kit::{self, Surface, Tone};
use switchboard_ui::{MenuOption, Theme};

use super::hunk_sides::side_by_side;
use super::own::Choice;
use super::reading::{Does, PROSE, Row, SIDE_BY_SIDE, counted, edge_of, pieces, with_colors};
use super::{App, Msg};
use crate::git::{self, Change, Why};
use crate::host::host;
use crate::runs::{self, Output, Pair, Run, Runs, Status, TITLE};
use crate::story::HunkLine;

/// The column's section the chapter is, past any of the story's.
pub(super) const RUNS: usize = usize::MAX;

/// What the menu's option says, and what it sends the tab's Claude.
pub(super) const SHOW: &str = "Show what it does when it runs";
const COMMAND: &str = "/behavior-diff";

/// How often the runs are looked for while the diff is open.
const EVERY: Duration = Duration::from_secs(1);

/// The checkout whose runs are looked for, with HEAD and the change's merge
/// base now.
type Target = Option<(PathBuf, String, String)>;

/// The thread looking for the runs while the live diff is open.
pub(super) struct Watch {
    target: Arc<Mutex<Target>>,
    stop: Arc<AtomicBool>,
}

impl Watch {
    fn start(tx: Sender<Msg>) -> Watch {
        let target: Arc<Mutex<Target>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (at, stopped) = (target.clone(), stop.clone());
        std::thread::spawn(move || {
            // The file last read, when it was written and the base then.
            let mut said = None;
            // The git directory of the checkout looked at, whose branch is
            // read at each look, since it may be switched under the diff.
            let mut git_dir: Option<(PathBuf, Option<PathBuf>)> = None;
            while !stopped.load(Ordering::Relaxed) {
                let now = at.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let found = now.and_then(|(top, head, base)| {
                    if git_dir.as_ref().is_none_or(|(t, _)| *t != top) {
                        let found = git::facts(&top).ok().map(|f| f.git_dir);
                        git_dir = Some((top.clone(), found));
                    }
                    let dir = git_dir.as_ref().and_then(|(_, d)| d.as_ref());
                    let branch = dir.and_then(|d| git::branch_of(d));
                    let folder = runs::folder(&top, branch.as_deref());
                    let (file, at) = runs::file_in(&folder, &head, &base)?;
                    Some((file, at, base))
                });
                if found != said {
                    // One that can't be read yet is tried again, the runs
                    // before it kept on the screen.
                    let read = found
                        .as_ref()
                        .map(|(file, at, base)| Ok(runs::read(file, *at)?.against(base)));
                    let runs = match read {
                        Some(Err::<_, String>(_)) => None,
                        Some(Ok(runs)) => Some(Some(Box::new(runs))),
                        None => Some(None),
                    };
                    if let Some(runs) = runs {
                        said = found;
                        if tx.send(Msg::Runs(runs)).is_err() {
                            break;
                        }
                    }
                }
                std::thread::sleep(EVERY);
            }
        });
        Watch { target, stop }
    }

    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl App {
    // ── Finding them ────────────────────────────────────────────────────────

    /// Looks for the runs while the diff is open, from now on.
    pub(super) fn watch_runs(&mut self) {
        self.runs_watch = Some(Watch::start(self.tx.clone()));
        self.look_for_runs();
    }

    /// The watch told which checkout's runs to look for, and where HEAD is.
    pub(super) fn look_for_runs(&mut self) {
        let (Some(watch), Some(change)) = (&self.runs_watch, &self.change) else {
            return;
        };
        // Once HEAD moves, the merge base read with the change may not be
        // the branch's any more, so nothing is said of it.
        let base = match self.behind {
            Some(_) => String::new(),
            None => change.left.clone(),
        };
        let target = Some((change.top.clone(), self.head_now().to_string(), base));
        *watch.target.lock().unwrap_or_else(|e| e.into_inner()) = target;
    }

    /// The runs found, or gone: the column laid out again with them.
    pub(super) fn runs_found(&mut self, runs: Option<Box<Runs>>) {
        let chosen = self.left_out_chosen();
        self.runs = runs;
        self.relay();
        if self.section() == RUNS && self.shown_runs().is_none() {
            self.go_to_section(0);
        }
        // The chapter coming or going moves the outline's other entries.
        self.follow_column();
        self.choose_left_out(chosen.as_deref());
    }

    /// HEAD's commit as last looked at.
    pub(super) fn head_now(&self) -> &str {
        let read = self.read.as_ref().map_or("", |r| r.commit.as_str());
        self.behind.as_deref().unwrap_or(read)
    }

    /// Whether the story on the screen has the chapter: one told, never the
    /// page of what isn't committed yet, which nothing is run for, nor, in
    /// the workspace, a diff against a base you named, since the runs are
    /// against M-d's.
    fn tells_runs(&self) -> bool {
        let named = |c: &Change| self.opts.server && c.why == Why::Named;
        let its_own = |c: &Change| !c.working() && !named(c);
        self.told.is_some() && self.change.as_ref().is_some_and(its_own)
    }

    /// The runs the chapter shows.
    pub(super) fn shown_runs(&self) -> Option<&Runs> {
        self.runs.as_deref().filter(|_| self.tells_runs())
    }

    // ── The menu ────────────────────────────────────────────────────────────

    /// The view's menu's options about the runs: running them, in the
    /// workspace, and the images of the pair under the cursor, else of the
    /// first.
    pub(super) fn runs_options(&mut self) -> Vec<(Choice, String)> {
        let mut options = Vec::new();
        if self.opts.server && self.tells_runs() && !self.in_history {
            options.push((Choice::RunIt, SHOW.to_string()));
        }
        if self.on_story() {
            let under_cursor = match self.row_at_cur().map(|r| r.does) {
                Some(Does::Images { run, pair }) => Some((run, pair)),
                _ => None,
            };
            let first = self.shown_runs().and_then(|runs| {
                let run = runs.runs.iter().position(|r| !r.images.is_empty())?;
                Some((run, 0))
            });
            options.extend(
                under_cursor
                    .or(first)
                    .and_then(|(run, pair)| self.images_option(run, pair)),
            );
        }
        options
    }

    /// The option that shows a pair's images, in the workspace, whose side
    /// panel shows them.
    fn images_option(&self, run: usize, pair: usize) -> Option<(Choice, String)> {
        let images = self.pair(run, pair).filter(|_| self.opts.server)?;
        let words = match (&images.before, &images.after) {
            (Some(_), Some(_)) => "Show the images before and after",
            (Some(_), None) => "Show the image before",
            _ => "Show the image after",
        };
        Some((Choice::Images { run, pair }, words.to_string()))
    }

    fn pair(&self, run: usize, pair: usize) -> Option<&Pair> {
        self.shown_runs()?.runs.get(run)?.images.get(pair)
    }

    /// The menu of a line naming a pair of images, beside a click or in the
    /// middle; the view's where there is nothing to show them in.
    pub(super) fn open_images_menu(&mut self, run: usize, pair: usize, near: Option<(u16, u16)>) {
        let name = self.pair(run, pair).map(|p| p.name.clone());
        let option = self.images_option(run, pair);
        let (Some(name), Some((choice, words))) = (name, option) else {
            return self.open_menu(near);
        };
        self.pending = None;
        self.selection = None;
        self.open_titled(&name, near, vec![choice], vec![MenuOption::new(&words)]);
    }

    /// "Show what it does when it runs": the skill sent to the tab's
    /// Claude, which takes the focus, and its place back from the diff.
    pub(super) fn run_it(&mut self) {
        // The checkout the diff shows, which another of the tab's PRs picked
        // for M-d has apart from the tab's own.
        let Some(top) = self.change.as_ref().map(|c| c.top.clone()) else {
            return;
        };
        if let Err(why) = host().send_to_claude(&format!("{COMMAND} {}", top.display())) {
            self.say(why);
        }
    }

    /// A pair's images shown in the side panel, or by the desktop's viewer
    /// where there is no room, which the workspace says why.
    pub(super) fn show_images(&mut self, run: usize, pair: usize) {
        let Some(images) = self.pair(run, pair) else {
            return;
        };
        let text = |file: &PathBuf| file.to_string_lossy().into_owned();
        let args = match (&images.before, &images.after) {
            (Some(before), Some(after)) => vec![
                "look".to_string(),
                "--over".to_string(),
                "--before-after".to_string(),
                text(before),
                text(after),
            ],
            (Some(one), None) | (None, Some(one)) => {
                vec!["look".to_string(), "--over".to_string(), text(one)]
            }
            (None, None) => return,
        };
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let said = match host().command(&args) {
            Some((0, out, _)) => out.trim().to_string(),
            Some((_, _, err)) => format!("Couldn't show them: {}", err.trim()),
            None => "Couldn't ask the workspace to show them.".into(),
        };
        if !said.is_empty() {
            self.say(said);
        }
    }

    // ── The chapter ─────────────────────────────────────────────────────────

    /// The chapter's rows: the runs, or, where they could be made and
    /// haven't been, what makes them, as part of the case.
    pub(super) fn runs_rows(&self, cols: usize, theme: &Theme) -> Vec<Row> {
        let heading = |right| {
            let title = vec![Span::styled(TITLE, Tone::Text.bold(theme))];
            kit::header_bar(cols, title, right, theme)
        };
        let lines = |text: &str, tone: Tone| -> Vec<Vec<Span<'static>>> {
            wrap(text, cols.saturating_sub(2).max(10))
                .into_iter()
                .map(|line| vec![Span::styled(format!(" {line}"), tone.style(theme))])
                .collect()
        };
        let Some(runs) = self.shown_runs() else {
            let fills = format!("Nothing has run yet: \"{SHOW}\" in the menu (m) fills this.");
            if !self.opts.server || !self.tells_runs() {
                return Vec::new();
            }
            return std::iter::once(heading(Vec::new()))
                .chain(lines(&fills, Tone::Faint))
                .chain([Vec::new()])
                .map(|spans| Row::plain(0, spans))
                .collect();
        };
        let count = Span::styled(counted(runs.runs.len(), "run"), Tone::Dim.style(theme));
        let mut rows = vec![Row::plain(RUNS, heading(vec![count]))];
        let mut under = Vec::new();
        if let Some(words) = runs.out_of_date(self.head_now()) {
            let again = if self.opts.server {
                format!(" · \"{SHOW}\" in the menu (m) runs it again")
            } else {
                String::new()
            };
            under.extend(lines(&format!("{words}{again}"), Tone::Needs));
        }
        under.extend(lines(&runs.provenance(), Tone::Faint));
        if runs.uncommitted {
            let words = "With edits that weren't committed, so these runs are left out of the story as Markdown and its page.";
            under.extend(lines(words, Tone::Needs));
        }
        rows.extend(under.into_iter().map(|spans| Row::plain(RUNS, spans)));
        for (i, run) in runs.runs.iter().enumerate() {
            rows.push(Row::plain(RUNS, Vec::new()));
            self.run_rows(&mut rows, i, run, cols, theme);
        }
        rows.push(Row::plain(RUNS, Vec::new()));
        rows
    }

    /// One run's box.
    fn run_rows(&self, rows: &mut Vec<Row>, at: usize, run: &Run, cols: usize, theme: &Theme) {
        let faint = Tone::Faint.style(theme);
        let status = |s: Status| {
            let tone = match s {
                Status::Exit(0) => Tone::Done,
                _ => Tone::Failed,
            };
            Span::styled(s.words(), tone.style(theme))
        };
        let statuses = vec![
            Span::styled("before ", faint),
            status(run.before),
            Span::styled("  after ", faint),
            status(run.after),
        ];
        // A command too long for the edge beside its statuses is whole
        // under it, wrapped, the statuses kept.
        let beside = cols.saturating_sub(kit::spans_width(&statuses) + 12);
        let fits = width(&run.command) <= beside;
        let title = if fits {
            run.command.clone()
        } else {
            switchboard_ui::draw::cut(&run.command, beside.max(1))
        };
        let frame = kit::section_box(cols, &title, Vec::new(), statuses, theme);
        let edge = rows.len();
        rows.push(edge_of(Row::plain(RUNS, frame.top.clone())));
        let inside = |rows: &mut Vec<Row>, pad: usize, row: Row| {
            rows.push(Row {
                spans: frame.row(row.spans.clone(), pad),
                frame: Some(pad),
                pins: vec![rows.len() - edge],
                ..row
            });
        };
        let prose = frame.inner(1).clamp(10, PROSE);
        let whole = (!fits).then_some((&run.command, Tone::Text));
        for (text, tone) in whole.into_iter().chain([(&run.why, Tone::Dim)]) {
            for line in wrap(text, prose).into_iter().filter(|l| !l.is_empty()) {
                let spans = vec![Span::styled(line, tone.style(theme))];
                inside(rows, 1, Row::plain(RUNS, spans));
            }
        }
        if let Some(words) = run.output.words() {
            let spans = vec![Span::styled(words, faint)];
            inside(rows, 1, Row::plain(RUNS, spans));
        }
        if let Output::Differs { hunks, more, .. } = &run.output {
            for (k, hunk) in hunks.iter().enumerate() {
                if k > 0 {
                    let apart = vec![Span::styled("⋯", faint)];
                    inside(rows, 1, Row::plain(RUNS, apart));
                }
                for (spans, bg) in self.output_rows(hunk, cols, frame.inner(0), theme) {
                    let row = Row {
                        bg,
                        ..Row::plain(RUNS, spans)
                    };
                    inside(rows, 0, row);
                }
            }
            if *more > 0 {
                let words = format!("… {} more", counted(*more, "line"));
                inside(rows, 1, Row::plain(RUNS, vec![Span::styled(words, faint)]));
            }
        }
        for (k, pair) in run.images.iter().enumerate() {
            let side = |file: &Option<PathBuf>| {
                let name = file.as_deref().and_then(|f| f.file_name());
                name.map_or("none".to_string(), |n| n.to_string_lossy().into_owned())
            };
            let dim = Tone::Dim.style(theme);
            let spans = vec![
                Span::styled("▣ ", Tone::Accent.style(theme)),
                Span::styled(pair.name.clone(), Tone::Accent.bold(theme)),
                Span::styled("   before ", faint),
                Span::styled(side(&pair.before), dim),
                Span::styled("   after ", faint),
                Span::styled(side(&pair.after), dim),
            ];
            let row = Row {
                does: Does::Images { run: at, pair: k },
                ..Row::plain(RUNS, spans)
            };
            inside(rows, 1, row);
        }
        rows.push(edge_of(Row::plain(RUNS, frame.bottom.clone())));
    }

    /// A part of an output that changed, `inner` columns wide: side by side
    /// where the column has room, as a hunk is, else the lines taken out
    /// over those that came, each with the surface it is drawn on.
    fn output_rows(
        &self,
        hunk: &[HunkLine],
        cols: usize,
        inner: usize,
        theme: &Theme,
    ) -> Vec<(Vec<Span<'static>>, Option<ratatui::style::Color>)> {
        if self.opts.side_by_side && cols >= SIDE_BY_SIDE {
            return side_by_side(hunk, None, &[], inner, self.palette(), theme)
                .into_iter()
                .map(|(spans, ..)| (spans, None))
                .collect();
        }
        let (removed, _, added, _) = self.palette();
        let mut rows = Vec::new();
        for (mark, text, old, new) in hunk {
            let (bg, tone, number) = match mark {
                '+' => (added, Tone::Done, new),
                '-' => (removed, Tone::Failed, old),
                _ => (Surface::Sunken.color(theme), Tone::Faint, new),
            };
            let (text, _) = with_colors(text, None);
            for (k, piece) in pieces(&text, inner.saturating_sub(8))
                .into_iter()
                .enumerate()
            {
                let number = number
                    .filter(|_| k == 0)
                    .map_or(String::new(), |n| n.to_string());
                let mark = if k == 0 { *mark } else { ' ' };
                let spans = vec![
                    Span::styled(format!("{number:>5} "), Tone::Faint.style(theme)),
                    Span::styled(format!("{mark} "), tone.style(theme)),
                    Span::styled(piece, Style::new().patch(Tone::Text.style(theme))),
                ];
                rows.push((spans, Some(bg)));
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::super::reading::Item;
    use super::super::tests::{clipboard, enter, press, screen, story_app};
    use super::super::{Focus, Msg};
    use super::*;
    use crate::runs::tests::Folder;

    /// The Story view of the fixture's change, read at commit `R`, in the
    /// workspace.
    fn in_workspace() -> App {
        let mut app = story_app();
        app.opts.server = true;
        app.change.as_mut().unwrap().why = Why::Own;
        app.relay();
        app
    }

    /// With runs made at `commit`, found as the watch finds them.
    fn with_runs(name: &str, commit: &str) -> (App, Folder) {
        let folder = Folder::new(name);
        folder.write("k1", commit);
        let mut app = in_workspace();
        let found = runs::read_at(&folder.0, commit, "1a2b3c4d5e")
            .unwrap()
            .unwrap();
        app.event(Msg::Runs(Some(Box::new(found))));
        (app, folder)
    }

    /// The chapter's text, else the case's, which says what fills it.
    fn column(app: &mut App) -> String {
        let runs = app.shown_runs().is_some();
        app.go_to_section(if runs { RUNS } else { 0 });
        app.column_lines().join("\n")
    }

    fn labels(app: &mut App) -> Vec<String> {
        app.menu_choices().into_iter().map(|(_, l)| l).collect()
    }

    #[test]
    fn the_runs_are_a_chapter_after_the_case_with_each_side_s_status_and_text() {
        let (mut app, _folder) = with_runs("app-chapter", "R");
        assert_eq!(app.items()[..2], [Item::Case, Item::Runs]);
        let text = column(&mut app);
        assert_eq!(app.section(), RUNS);
        app.go_to_section(0);
        let at = |words: &str| {
            text.find(words)
                .unwrap_or_else(|| panic!("{words}: {text}"))
        };
        assert!(at("When it runs") < at("bin/desk arrivals"), "{text}");
        assert!(at("before exit 1  after exit 0") < at("What the desk reads."));
        assert!(text.contains("error: no list") && text.contains("walk-ins 1"));
        assert!(text.contains("Desk   before none   after 1-after.png"));
        assert!(!text.contains("Out of date"), "{text}");
        // ] from the case stops on it, and the outline follows.
        app.focus = Focus::New;
        app.chapter_step(1);
        assert_eq!(app.section(), RUNS);
        assert_eq!(app.items()[app.reader.item], Item::Runs);
        assert!(screen(&mut app).iter().any(|l| l.contains("1 run")));
    }

    #[test]
    fn it_is_out_of_date_once_head_moves_and_again_until_it_is_run_there() {
        let (mut app, folder) = with_runs("app-moved", "R");
        app.event(Msg::Head(app.watch_round, Some("d4e5f6a7b8".into())));
        let text = column(&mut app);
        assert!(
            text.contains("Out of date: run on R, the branch is now at d4e5f6a"),
            "{text}"
        );
        folder.write("k2", "d4e5f6a7b8");
        let again = runs::read_at(&folder.0, app.head_now(), "1a2b3c4d5e")
            .unwrap()
            .unwrap();
        app.event(Msg::Runs(Some(Box::new(again))));
        assert!(!column(&mut app).contains("Out of date"));
        // Nor does the story copied then call them so.
        app.copy_story();
        let copied = clipboard(&mut app);
        assert!(copied.contains("## When it runs"), "{copied}");
        assert!(!copied.contains("Out of date"), "{copied}");
    }

    #[test]
    fn with_nothing_run_it_says_what_fills_it_and_is_out_of_the_outline() {
        let mut app = in_workspace();
        assert!(!app.items().contains(&Item::Runs));
        assert!(
            column(&mut app).contains("Nothing has run yet: \"Show what it does when it runs\"")
        );
        assert!(labels(&mut app).contains(&SHOW.to_string()));
        // Runs gone again leave it so.
        let (mut app, _folder) = with_runs("app-gone", "R");
        app.go_to_section(RUNS);
        app.event(Msg::Runs(None));
        assert!(!app.items().contains(&Item::Runs));
        assert_eq!((app.section(), app.reader.item), (0, 0), "back on the case");
    }

    #[test]
    fn the_diff_alone_has_no_such_option_and_says_nothing_of_it() {
        let mut app = story_app();
        assert!(!app.opts.server);
        assert!(!labels(&mut app).contains(&SHOW.to_string()));
        assert!(!column(&mut app).contains("When it runs"));
    }

    #[test]
    fn a_diff_against_a_base_you_named_has_none_of_it() {
        let (mut app, _folder) = with_runs("app-named", "R");
        app.change.as_mut().unwrap().why = Why::Named;
        app.relay();
        assert!(!labels(&mut app).contains(&SHOW.to_string()));
        assert!(!column(&mut app).contains("When it runs"));
    }

    #[test]
    fn a_pair_of_images_has_a_menu_of_its_own_and_tab_reaches_it() {
        let (mut app, _folder) = with_runs("app-images", "R");
        let words = "Show the image after";
        assert!(labels(&mut app).contains(&words.to_string()));
        app.focus = Focus::New;
        app.go_to_section(RUNS);
        app.key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Tab,
            crossterm::event::KeyModifiers::NONE,
        ));
        let on = app.row_at_cur().unwrap().does;
        assert_eq!(on, Does::Images { run: 0, pair: 0 });
        enter(&mut app);
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains("Desk") && shown.contains(words), "{shown}");
    }

    #[test]
    fn the_outline_stays_on_its_chapter_as_the_runs_come_and_h_goes_back_to_them() {
        let (with, _folder) = with_runs("app-outline", "R");
        let runs = with.runs.clone();
        let mut app = in_workspace();
        app.go_to_section(2);
        app.event(Msg::Runs(runs));
        assert_eq!(app.section(), 2);
        assert_eq!(app.items()[app.reader.item], Item::Chapter(2));
        let left_out = app.items().len() - 1;
        app.choose_item(left_out);
        app.event(Msg::Runs(None));
        assert_eq!(app.reader.item, left_out - 1, "the same generated file");
        app.event(Msg::Runs(with.runs.clone()));
        // Forward and back over it, from the case and from a jump.
        app.go_to_section(0);
        app.chapter_step(1);
        app.chapter_step(1);
        assert_eq!(app.section(), 1);
        app.chapter_step(-1);
        assert_eq!(app.section(), RUNS);
        app.focus = Focus::New;
        press(&mut app, "]");
        assert_eq!(app.section(), 1);
        press(&mut app, "H");
        assert_eq!(app.section(), RUNS);
    }

    #[test]
    fn runs_with_uncommitted_edits_say_so() {
        let (mut app, _folder) = with_runs("app-uncommitted", "R");
        let mut runs = app.runs.clone().unwrap();
        runs.uncommitted = true;
        app.event(Msg::Runs(Some(runs)));
        assert!(column(&mut app).contains("With edits that weren't committed"));
    }

    #[test]
    fn in_a_narrow_column_the_old_lines_are_over_the_new() {
        let (mut app, _folder) = with_runs("app-narrow", "R");
        press(&mut app, "j");
        let rows = app.runs_rows(80, &app.theme());
        let at = |words: &str| rows.iter().position(|r| r.text().contains(words)).unwrap();
        assert!(at("- error: no list") < at("+ arrivals 3"));
        assert!(rows.iter().all(|r| width(&r.text()) <= 80));
    }
}
