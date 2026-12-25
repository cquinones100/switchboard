//! The CI view (`MissionView`): your PRs failing, running and passing
//! from the CI source, each failed check with the log line that says why;
//! `j` and `k` walk the PRs and their failed checks' lines, the chosen
//! check's failing step in a pane beside the list (under it on a narrow
//! screen), and its menu the chosen check's: a CI loop on it, its log
//! read beside, its tab, its link.

use crate::mission::page::{self, Paged, Stop};
use ratatui::style::Style;
use ratatui::text::Span;
use serde_json::Value;

use super::choices::{Choice, Ctx, Do, MenuFacts, Work, choice, pr_places, text};
use super::mission_view::{Asking, Canvas, MissionView};
use super::render::{About, RED, Row, SIDE_AT, bold, fg, lit, pane_bar, side_hits};
use super::view_acts::{Facts, Whole};
use super::views::{self, Group, View, ViewId};
use super::{Focus, HitBox, Mission, Spot};
use crate::items::{Item, ViewData};
use crate::mux::input::Key;
use crate::mux::server::{ClientId, Server};
use crate::sidebar::model::{TabModel, TabState};
use crate::sidebar::render::Line;
use crate::sidebar::text;
use crate::sources::Sources;
use crate::ui::Theme;
use crate::ui::kit::nav::{self, Move};
use crate::ui::kit::{self, Mark, Tone};

/// Your pull requests failing, running and passing.
pub const ID: ViewId = ViewId::new("ci");

pub struct CiView;

impl MissionView for CiView {
    /// A row clicked in any view lets go of its chosen check, so it doesn't
    /// come back on the PR it was on.
    fn row_clicked(&self, m: &mut Mission) {
        choose_check(m, None);
    }

    fn whole_acts(&self, _items: &[Item], _shown: &[Item], f: &Facts) -> Vec<(String, Whole)> {
        if !f.github {
            return Vec::new();
        }
        vec![(
            "Read CI again now".to_string(),
            Whole::Refresh(crate::sources::CI),
        )]
    }

    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "CI"
    }

    fn about(&self) -> &'static str {
        "your pull requests failing, running and passing"
    }

    fn detail(&self) -> &'static str {
        "Failing, running and passing, each failed check with the log line that says why; the chosen check's failing step beside, l its whole log, o its tab, M-r the browser. Enter starts a CI loop on it. Needs GitHub; Settings' \"CI\" (view_ci)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "github", "ci"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Code, 2)
    }

    /// The CI source's PRs, each with where it is landing, by section.
    fn data(&self, s: &mut Server, _asking: &Asking<'_>) -> Option<ViewData> {
        let mut d = s.part::<Sources>().view(crate::sources::CI)?.clone();
        d.items = views::ci_sections(&s.ci_with_landing(d.items));
        Some(d)
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        let failing = view
            .data
            .items
            .iter()
            .filter(|i| !views::is_header(i) && views::ci_state(i) == "failing")
            .count();
        (failing, Tone::Failed)
    }

    fn nav_words(&self, n: usize, short: bool) -> String {
        if short {
            n.to_string()
        } else {
            format!("{n} failing")
        }
    }

    fn grouped(&self) -> bool {
        true
    }

    /// Whether its checks fail, run or pass moves its rows.
    fn follows_chosen(&self, _m: &Mission) -> bool {
        true
    }

    fn came_to(&self, s: &mut Server) {
        s.came_to_view(crate::sources::CI);
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        if v.loaded && v.data.setup.is_none() && !v.data.items.is_empty() {
            ci_rows(v, c.cols, c.rows, m, c.lines, c.hits);
        } else {
            super::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
        }
    }

    /// A failed check's line clicked: chosen, Enter on it once it is; a
    /// PR's own row clicked leaves its checks unchosen.
    fn clicked(&self, m: &mut Mission, spot: Spot) -> Option<bool> {
        let Spot::Check(i, n) = spot else {
            return None;
        };
        if i == m.cursor && m.chosen_check() == Some(n) {
            return Some(true);
        }
        m.cursor = i;
        choose_check(m, Some(n));
        Some(false)
    }

    /// Its menu is for the failed check chosen under its PR.
    fn menu_item(&self, m: &Mission, item: Item) -> Item {
        match m.chosen_check() {
            Some(n) => with_check(item, n),
            None => item,
        }
    }

    fn menu_in_the_app(
        &self,
        s: &Server,
        facts: &MenuFacts,
        item: &Item,
        list: Vec<Choice>,
    ) -> Vec<Choice> {
        every_check(item, list, &|item| {
            s.item_choices_given(facts, &ID, item, &[])
        })
    }

    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        let mut out = Vec::new();
        let ci = &item.data["ci"];
        let url = text(ci, "/url").to_string();
        let number = ci.get("number").and_then(Value::as_u64).unwrap_or(0);
        let (tab, dir) = pr_places(ctx, number, text(ci, "/repo"));
        // A tab already on it whose Claude is idle takes the CI loop
        // where it is; else a new tab on the PR's worktree starts with
        // it. A PR running or passing has nothing for it to fix.
        let failing = super::views::ci_state(item) == "failing";
        match &tab {
            _ if !failing => {}
            Some(t)
                if t.claude_pane.is_some()
                    && matches!(t.state, TabState::Idle | TabState::Done) =>
            {
                out.push(choice(
                    'c',
                    format!("Start a CI loop on it in tab {}", t.index),
                    Do::TypeInto {
                        tab: t.id,
                        pane: t.claude_pane.expect("checked"),
                        text: "/ci-loop".into(),
                    },
                ));
            }
            _ if crate::worktree::PR_URL.is_match(&url) => out.push(choice(
                'c',
                "Start a CI loop on it in a new tab",
                Do::StartIn {
                    dir,
                    work: Work::Pr {
                        url: url.clone(),
                        prompt: Some("/ci-loop".into()),
                    },
                },
            )),
            _ => {}
        }
        if let Some(t) = tab {
            out.push(choice(
                'g',
                format!("Go to tab {}, where it is open", t.index),
                Do::GoTo(t.id),
            ));
        }
        // The failing job's log: the copy kept when the view read why it
        // failed, else GitHub's.
        let job = text(ci, "/job");
        let repo = text(ci, "/repo");
        if !job.is_empty() && !repo.is_empty() {
            let name = text(ci, "/jobName");
            let line = ci
                .get("checks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|c| c["job"].as_str() == Some(job))
                .and_then(|c| c.pointer("/step/first"))
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            out.push(choice(
                'l',
                format!("Read the failing log ({name}) in a pane beside"),
                Do::ReadLog {
                    repo: repo.to_string(),
                    job: job.to_string(),
                    name: name.to_string(),
                    line,
                },
            ));
        }
        let check = text(ci, "/check/url");
        if !check.is_empty() {
            out.push(choice(
                'o',
                "Open the failing check in the browser",
                Do::Open(check.to_string()),
            ));
        }
        // A train of Switchboard's merge queue: its branch on GitHub.
        let train = ci.get("train").and_then(Value::as_bool) == Some(true);
        if train && !url.is_empty() {
            out.push(choice(
                'p',
                "Open the train's branch in the browser",
                Do::Open(url.clone()),
            ));
            out.push(choice('y', "Copy its link", Do::Copy(url)));
        } else if !url.is_empty() {
            out.push(choice(
                'v',
                "Read the PR here, in a pane beside",
                Do::ReadHere(url.clone()),
            ));
            out.push(choice(
                'p',
                "Open the PR in the browser",
                Do::Open(url.clone()),
            ));
            out.push(choice('y', "Copy its link", Do::Copy(url)));
        }
        out
    }

    /// Why the default branch failed, which a source's line in the
    /// sidebar may cut.
    fn notice_whole(&self) -> bool {
        true
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }

    fn key(&self, _s: &mut Server, _client: ClientId, m: &mut Mission, k: Key) -> bool {
        ci_key(m, k)
    }
}

/// A PR's menu with each failed check's log and page, named, where a terminal
/// has `j` and `k` choose the check first: `list` its menu for the first,
/// `menu_of` the menu of the item for one of them.
fn every_check(
    item: &Item,
    mut list: Vec<Choice>,
    menu_of: &dyn Fn(&Item) -> Vec<Choice>,
) -> Vec<Choice> {
    let checks = views::ci_checks(item).len();
    if checks < 2 {
        return list;
    }
    let about = |item: &Item, path: &str| text(&item.data["ci"], path).to_string();
    let is_a_checks = |c: &Choice, page: &str| match &c.act {
        Do::ReadLog { .. } => true,
        Do::Open(url) => url == page,
        _ => false,
    };
    let first = about(&with_check(item.clone(), 0), "/check/url");
    let at = list.iter().position(|c| is_a_checks(c, &first));
    let at = at.unwrap_or(list.len());
    list.retain(|c| !is_a_checks(c, &first));
    let mut each = Vec::new();
    for n in 0..checks {
        let item = with_check(item.clone(), n);
        let (page, name) = (about(&item, "/check/url"), about(&item, "/jobName"));
        for mut c in menu_of(&item) {
            if !is_a_checks(&c, &page) {
                continue;
            }
            if matches!(c.act, Do::Open(_)) {
                c.label = format!("Open the failing check ({name}) in the browser");
            }
            each.push(c);
        }
    }
    list.splice(at..at, each);
    list
}

/// Chooses the chosen CI item's failed check `n`, or its own row with
/// none; the pane beside starts again where it shows that check's line
/// that says why.
pub(crate) fn choose_check(m: &mut Mission, n: Option<usize>) {
    let chosen = m.chosen_item().and_then(|item| {
        let key = views::ci_check_key(views::ci_checks(item).get(n?)?);
        Some((item.id.clone(), key))
    });
    let was = m.chosen_check();
    m.ci_check = chosen;
    if m.chosen_check() != was {
        m.side = None;
    }
}

/// A CI item as its failed check `n` would be its only one: the check's
/// job, name and link in its place, so its menu reads that check's log
/// and opens that check.
pub(crate) fn with_check(mut item: Item, n: usize) -> Item {
    let Some(check) = views::ci_checks(&item).get(n).map(|c| (*c).clone()) else {
        return item;
    };
    if let Some(ci) = item.data.get_mut("ci").and_then(Value::as_object_mut) {
        let logged = check.get("step").is_some_and(Value::is_object);
        ci.insert(
            "job".into(),
            check.get("job").cloned().unwrap_or(Value::Null),
        );
        ci.insert(
            "jobName".into(),
            check.get("name").cloned().unwrap_or(Value::Null),
        );
        ci.insert("logged".into(), Value::Bool(logged));
        ci.insert("check".into(), check);
    }
    item
}

/// What a key does in the CI view, before mission control's
/// own keys: `j` and `k` move through the PRs and their failed checks'
/// lines. What acts on the chosen check is in its menu, which Enter opens.
/// True when it took the key.
fn ci_key(m: &mut Mission, k: Key) -> bool {
    let Some(view) = m.current().filter(|v| v.id == ID) else {
        return false;
    };
    let count = view.data.items.len() as isize;
    let Some(item) = m.chosen_item().cloned() else {
        return false;
    };
    let checks: Vec<Value> = views::ci_checks(&item).into_iter().cloned().collect();
    let check = m.chosen_check();
    let down = nav::step(k) == Some(Move::Down);
    let up = nav::step(k) == Some(Move::Up);
    if (down || up) && m.focus.is_some() {
        // Moving takes the focus Tab gave a name or the filter back to the
        // items, as moving between rows does.
        m.focus = Some(Focus::Item);
    }
    if down {
        match check {
            None if !checks.is_empty() => choose_check(m, Some(0)),
            Some(n) if n + 1 < checks.len() => choose_check(m, Some(n + 1)),
            _ => {
                // The last line of the last PR stays where it is.
                let was = m.cursor;
                let to = super::serve::row_step(m, 1);
                super::serve::move_to(m, to, count);
                if m.cursor != was {
                    choose_check(m, None);
                }
            }
        }
        return true;
    }
    if up {
        match check {
            Some(0) => choose_check(m, None),
            Some(n) => choose_check(m, Some(n - 1)),
            None => {
                let was = m.cursor;
                let to = super::serve::row_step(m, -1);
                super::serve::move_to(m, to, count);
                let last = m
                    .chosen_item()
                    .map(|i| views::ci_checks(i).len())
                    .filter(|_| m.cursor != was)
                    .and_then(|n| n.checked_sub(1));
                choose_check(m, last);
            }
        }
        return true;
    }
    false
}

impl Server {
    /// A CI job's log in a pane beside the one you're in, in place of one
    /// read there before, paged from `line` (its failing step's first) or
    /// else from its end (`switchboard view --log --repo --job`), as the CI
    /// view's "Read the failing log" showed it in a popup with `less +G`:
    /// the copy the lookup kept, else GitHub's, and GitHub's again on r and
    /// on M-p's "Read this view again".
    pub(crate) fn read_ci_log(
        &mut self,
        client: ClientId,
        repo: &str,
        job: &str,
        line: Option<usize>,
    ) {
        let mut args = vec!["view".to_string(), "--log".into()];
        args.extend(line.map(|n| format!("+{n}")));
        args.extend([
            "--repo".into(),
            repo.to_string(),
            "--job".into(),
            job.to_string(),
        ]);
        self.page_beside(client, crate::views::again::CI_LOG, args);
    }
}

/// The lines the CI pane leaves above the line that says why when it
/// first shows a check (`Mission::side_start`).
pub const CI_ABOVE_WHY: usize = 6;
/// The CI list's width beside the pane, at its narrowest and widest.
const CI_LIST_MIN: usize = 56;
const CI_LIST_MAX: usize = 84;

/// The tab open on PR `number` of `repo`, as `choices::pr_places` finds it,
/// so #42 in one repository never names another's tab; a PR with no
/// repository matches by number.
pub fn tab_of_pr<'a>(tabs: &'a [TabModel], number: u64, repo: &str) -> Option<&'a TabModel> {
    let in_repo = |t: &TabModel| {
        repo.is_empty()
            || t.pr_repo
                .as_deref()
                .or(t.repo.as_deref())
                .is_some_and(|r| r.eq_ignore_ascii_case(repo))
    };
    tabs.iter()
        .find(|t| number > 0 && t.pr == Some(number) && in_repo(t))
}

/// A CI item's PR number and repository.
pub fn ci_pr(item: &Item) -> (u64, &str) {
    let ci = &item.data["ci"];
    (
        ci["number"].as_u64().unwrap_or(0),
        ci["repo"].as_str().unwrap_or(""),
    )
}

/// How long a check ran: "45s", "4m 12s", "1h 3m".
fn ran_for(secs: i64) -> String {
    match secs.max(0) {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m {}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

/// The pane's row of a check's line that says why: under the pane's head,
/// at its place in the step; `None` when its log wasn't read.
pub fn ci_why_row(item: &Item, check: usize) -> Option<usize> {
    let checks = views::ci_checks(item);
    let at = checks.get(check)?.pointer("/step/whyAt")?.as_u64()?;
    Some(3 + at as usize)
}

/// A failed check's line that says why, numbered as in its whole log.
fn ci_why_marked(check: &serde_json::Value, inner: usize, theme: &Theme) -> Vec<Span<'static>> {
    let step = &check["step"];
    match (step["whyAt"].as_u64(), step["first"].as_u64()) {
        (Some(at), Some(first)) => {
            let n = (first + at) as usize;
            let why = check["why"].as_str().unwrap_or("");
            kit::marked(n, n.to_string().len(), why, inner, theme)
        }
        _ => vec![Span::styled("Its log wasn't read.", fg(theme.faint))],
    }
}

/// The chosen failed check beside the CI list: its name, a dim line of its
/// PR, run, how long it ran and its failing step's name, a rule, then the
/// step's lines numbered as in the whole log, the line that says why
/// marked (`kit::marked`); under them each other failed check of the PR,
/// its name and its own line that says why.
fn ci_about(item: &Item, chosen: usize, side_w: usize, theme: &Theme) -> About {
    let inner = side_w.saturating_sub(3);
    let checks = views::ci_checks(item);
    let Some(check) = checks.get(chosen) else {
        return About::default();
    };
    let ci = &item.data["ci"];
    let step = &check["step"];
    let mut facts: Vec<String> = Vec::new();
    match ci["number"].as_u64().filter(|n| *n > 0) {
        Some(n) => facts.push(format!("#{n}")),
        None => facts.extend(ci["branch"].as_str().map(str::to_string)),
    }
    if let Some(run) = check["run"].as_str() {
        facts.push(format!("run {run}"));
    }
    if let Some(secs) = check["secs"].as_i64() {
        facts.push(ran_for(secs));
    }
    if let Some(name) = step["name"].as_str().filter(|n| !n.is_empty()) {
        facts.push(format!("the failing step, {name}"));
    } else if step.is_object() {
        facts.push("the log's last lines".into());
    }
    let name = check["name"].as_str().unwrap_or("check");
    let mut lines = kit::pane(
        name,
        vec![Span::styled(facts.join(" · "), fg(theme.dim))],
        inner,
        theme,
    );
    match step["lines"].as_array() {
        Some(step_lines) => {
            let first = step["first"].as_u64().unwrap_or(1) as usize;
            let why_at = step["whyAt"].as_u64().map(|n| n as usize);
            let num_w = (first + step_lines.len()).to_string().len();
            for (i, text) in step_lines.iter().enumerate() {
                let text = text.as_str().unwrap_or("");
                if Some(i) == why_at {
                    lines.push(kit::marked(first + i, num_w, text, inner, theme));
                    continue;
                }
                lines.push(vec![
                    Span::styled(format!(" {:>num_w$} ", first + i), fg(theme.faint)),
                    Span::styled(text.to_string(), fg(theme.text)),
                ]);
            }
        }
        None if check["job"].is_string() => lines.push(vec![Span::styled(
            "Its log wasn't read this look.",
            fg(theme.faint),
        )]),
        None => lines.push(vec![Span::styled(
            "Not a GitHub Actions job, with no log to read here: M-r opens it in the browser.",
            fg(theme.faint),
        )]),
    }
    for (_, other) in checks.iter().enumerate().filter(|(i, _)| *i != chosen) {
        lines.push(Vec::new());
        lines.push(vec![kit::head_rule(inner, theme)]);
        lines.push(vec![
            kit::mark(Mark::Failed, 0, theme),
            Span::raw(" "),
            Span::styled(
                other["name"].as_str().unwrap_or("check").to_string(),
                bold(theme.text),
            ),
        ]);
        lines.push(ci_why_marked(other, inner, theme));
    }
    About {
        lines,
        pictures: Vec::new(),
    }
}

/// A CI row's left part and its right (the PR's tab), `cols` wide.
fn with_right(
    left: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    cols: usize,
) -> Vec<Span<'static>> {
    let right_w = text::spans_width(&right);
    let mut out = text::fit_spans(left, cols.saturating_sub(right_w + 1), Style::new());
    out.extend(right);
    out.push(Span::raw(" "));
    out
}

/// The CI view: its sections' labels with their counts; each
/// failing PR its mark, number, title and tab, a dim line of its
/// repository, branch and checks failed, and a line for each failed check
/// with why it failed; each running or passing PR a line. On a wide
/// screen the chosen check's failing step is a pane beside the list; on a
/// narrow one under it.
pub(crate) fn ci_rows(
    view: &View,
    cols: usize,
    rows: usize,
    m: &Mission,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) {
    let theme = &m.snap.theme;
    if let Some(e) = &view.data.error {
        for w in text::wrap(e, cols.saturating_sub(4)) {
            lines.push(
                Row::default()
                    .put(format!("  {w}"), fg(RED))
                    .take()
                    .line(cols, None),
            );
        }
    }
    let top = lines.len();
    let body = rows.saturating_sub(1 + top);
    let wide = cols >= SIDE_AT;
    let list_w = if wide {
        (cols * 2 / 5).clamp(CI_LIST_MIN, CI_LIST_MAX)
    } else {
        cols
    };
    let cursor = usize::try_from(m.cursor).ok();
    let check = m.chosen_check();
    let chosen_item = cursor.and_then(|c| view.data.items.get(c));
    let shows_pane = chosen_item.is_some_and(|i| !views::ci_checks(i).is_empty());
    // The list's lines, each with what a click on it chooses.
    let mut entries: Vec<(Vec<Span<'static>>, Option<Spot>)> = Vec::new();
    let mut chosen_line = 0;
    for (index, item) in view.data.items.iter().enumerate() {
        if views::is_header(item) {
            let count = item.data["count"].as_u64().unwrap_or(0) as usize;
            let tone = match item.id.strip_prefix("header:") {
                Some("running") => Tone::Working,
                Some("passing") => Tone::Done,
                _ => Tone::Failed,
            };
            if !entries.is_empty() {
                entries.push((Vec::new(), None));
            }
            entries.push((
                kit::label(&item.title, tone, Some(count), list_w, theme),
                None,
            ));
            continue;
        }
        let at = index as isize;
        let is_chosen = cursor == Some(index);
        let row_chosen = is_chosen && check.is_none();
        if row_chosen {
            chosen_line = entries.len();
        }
        let (number, repo) = ci_pr(item);
        let state = views::ci_state(item);
        let mark = match state {
            "running" => kit::mark(Mark::Working, m.snap.frame, theme),
            "passing" => kit::mark(Mark::Passed, 0, theme),
            _ => kit::mark(Mark::Failed, 0, theme),
        };
        let title = item
            .title
            .split_once(' ')
            .filter(|(n, _)| n.starts_with('#'))
            .map_or(item.title.as_str(), |(_, t)| t);
        let mut left = vec![mark, Span::raw(" ")];
        if number > 0 {
            left.push(Span::styled(
                format!("#{number} "),
                Tone::Accent.style(theme),
            ));
        }
        left.push(Span::styled(title.to_string(), Tone::Text.bold(theme)));
        // A running or passing PR's counts sit at the right, before its
        // tab, so a long title is cut rather than them.
        let mut right = Vec::new();
        if state != "failing" {
            right.push(Span::styled(format!("{}  ", item.detail), fg(theme.dim)));
        }
        match (number, m.pr_tab(number, repo)) {
            (0, _) => {}
            (_, Some(t)) => right.push(Span::styled(format!("tab {}", t.index), fg(theme.dim))),
            (_, None) => right.push(Span::styled("no tab", fg(theme.faint))),
        }
        let spot = Spot::Index(at);
        let hover = m.hover == Some(spot);
        let line = kit::row(
            with_right(left, right, list_w - 1),
            list_w,
            row_chosen,
            theme,
        );
        entries.push((if hover { lit(line, theme) } else { line }, Some(spot)));
        let ci = &item.data["ci"];
        // What the run means for landing in its repository's way (board
        // 196), under its title: its repository, the way and where it is
        // there, and the run's counts.
        let landing = ci["landing"].as_str().filter(|w| !w.is_empty());
        if state != "failing" {
            if let Some(words) = landing {
                let short = repo.rsplit('/').next().unwrap_or(repo);
                let line = kit::row(
                    vec![Span::styled(
                        format!("  {short} · {words} · {}", item.detail),
                        fg(theme.dim),
                    )],
                    list_w,
                    row_chosen,
                    theme,
                );
                entries.push((if hover { lit(line, theme) } else { line }, Some(spot)));
            }
            continue;
        }
        let mut facts: Vec<String> = [ci["repo"].as_str(), ci["branch"].as_str()]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if let (Some(f), Some(t)) = (ci["failed"].as_u64(), ci["total"].as_u64()) {
            facts.push(format!("{f} of {t} failed"));
        }
        // A train has no checks of its own: its detail says why it fails,
        // in place of its branch, which its title names.
        if ci["train"].as_bool() == Some(true) && !item.detail.is_empty() {
            facts.retain(|f| Some(f.as_str()) != ci["branch"].as_str());
            facts.push(item.detail.clone());
        }
        facts.extend(landing.map(str::to_string));
        let line = kit::row(
            vec![Span::styled(
                format!("  {}", facts.join(" · ")),
                fg(theme.dim),
            )],
            list_w,
            row_chosen,
            theme,
        );
        entries.push((if hover { lit(line, theme) } else { line }, Some(spot)));
        for (n, c) in views::ci_checks(item).into_iter().enumerate() {
            let check_chosen = is_chosen && check == Some(n);
            if check_chosen {
                chosen_line = entries.len();
            }
            let spot = Spot::Check(at, n);
            let line = kit::row(
                vec![
                    Span::raw("  "),
                    kit::mark(Mark::Failed, 0, theme),
                    Span::raw(" "),
                    Span::styled(
                        c["name"].as_str().unwrap_or("check").to_string(),
                        fg(theme.text),
                    ),
                    Span::styled(
                        format!("  {}", c["why"].as_str().unwrap_or("")),
                        fg(theme.dim),
                    ),
                ],
                list_w,
                check_chosen,
                theme,
            );
            let line = if m.hover == Some(spot) {
                lit(line, theme)
            } else {
                line
            };
            entries.push((line, Some(spot)));
        }
    }
    // The pane: beside the list on a wide screen, else under it, taking
    // what the list leaves of the screen's lower half.
    let pane_w = if wide { cols - list_w } else { cols };
    let list_h = if wide || !shows_pane {
        body
    } else {
        entries.len().max(1).min(body / 2)
    };
    let pane_top = if wide { top } else { top + list_h + 1 };
    let pane_h = if wide {
        body
    } else {
        body.saturating_sub(list_h + 1)
    };
    let about = chosen_item
        .filter(|_| shows_pane && pane_h > 0)
        .map(|item| ci_about(item, check.unwrap_or(0), pane_w, theme));
    if let Some(about) = &about {
        let x = if wide { list_w + 2 } else { 2 };
        side_hits(
            about.last_top(pane_h),
            x,
            pane_w - 2,
            pane_top,
            pane_h,
            hits,
        );
    }
    let pane_x = if wide { list_w + 2 } else { 2 };
    let (about, bar) = match about {
        Some(a) => {
            let top = m.side_top().min(a.last_top(pane_h));
            let total = a.lines.len();
            let bar_x = pane_x + pane_w - 3;
            let bar = pane_bar((total, top, pane_h), (bar_x, pane_top), hits, m);
            (a.window(top, pane_h).lines, bar)
        }
        None => (Vec::new(), Vec::new()),
    };
    let pane_inner = pane_w - 2 - usize::from(!bar.is_empty());
    let first = (chosen_line + 1).saturating_sub(list_h);
    // C-d and C-u page by these rows and where each PR and check was laid.
    let rows = list_h as u16;
    hits.push(page::mark(top, Paged::Rows { panel: false, rows }));
    for (i, (_, spot)) in entries.iter().enumerate() {
        let stop = match spot {
            Some(Spot::Index(at)) => Stop::Row(*at),
            Some(Spot::Check(at, n)) => Stop::Check(*at, *n),
            _ => continue,
        };
        let row = i as i32 - first as i32;
        hits.push(page::mark(top, Paged::Stop { stop, row }));
    }
    let shown: Vec<_> = entries.into_iter().skip(first).take(list_h).collect();
    for (i, (_, spot)) in shown.iter().enumerate() {
        if let Some(spot) = spot {
            hits.push(HitBox {
                y: (top + i) as u16,
                x0: 0,
                x1: list_w.saturating_sub(1) as u16,
                spot: *spot,
            });
        }
    }
    for i in 0..list_h {
        let mut spans = text::fit_spans(
            shown.get(i).map(|(l, _)| l.clone()).unwrap_or_default(),
            list_w,
            Style::new(),
        );
        if wide {
            spans.push(kit::rule_v(theme));
            spans.push(Span::raw(" "));
            spans.extend(text::fit_spans(
                about.get(i).cloned().unwrap_or_default(),
                pane_inner,
                Style::new(),
            ));
            spans.extend(bar.get(i).cloned());
        }
        lines.push(Line { spans, fill: None });
    }
    if !wide && pane_h > 0 {
        lines.push(Line {
            spans: vec![kit::rule(cols, theme)],
            fill: None,
        });
        for i in 0..pane_h {
            let mut spans = vec![Span::raw("  ")];
            spans.extend(text::fit_spans(
                about.get(i).cloned().unwrap_or_default(),
                pane_inner,
                Style::new(),
            ));
            spans.extend(bar.get(i).cloned());
            lines.push(Line { spans, fill: None });
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mission::choices;
    use crate::mission::render::tests::{list_view, mission, tab, texts};
    use std::path::{Path, PathBuf};

    /// The CI view: #12 failing two checks, the first with
    /// its step read, then #13 passing.
    pub(crate) fn ci_mission() -> Mission {
        let failing = Item::new("f", "#12 Fix").data(serde_json::json!({ "ci": {
            "number": 12, "repo": "acme/app", "state": "failing",
            "url": "https://github.com/acme/app/pull/12",
            "checks": [
                { "name": "test", "job": "77", "url": "https://github.com/acme/app/actions/runs/1/job/77",
                  "step": { "first": 40, "lines": ["Run test"], "whyAt": 0 } },
                { "name": "deploy", "job": null, "url": "https://ci.example/2" },
            ],
        } }));
        let passing = Item::new("p", "#13 Docs").data(serde_json::json!({ "ci": {
            "number": 13, "repo": "acme/app", "state": "passing" } }));
        let view = View {
            id: ID,
            title: "CI".into(),
            data: ViewData {
                items: views::ci_sections(&[failing, passing]),
                ..ViewData::default()
            },
            loaded: true,
        };
        let mut m = mission(vec![tab(1, "tab 1")], vec![view]);
        m.size = (3 * 56, 40);
        m.view = 1;
        m.cursor = 1;
        m
    }

    #[test]
    fn c_d_and_c_u_move_half_the_lists_drawn_rows_among_failed_checks() {
        use crate::mission::{HitBox, Spot};
        let mut m = ci_mission();
        let at = |m: &Mission| (m.cursor, m.chosen_check());
        // As drawn: the Failing heading, #12 with its two checks under it,
        // the Passing heading and #13, in a list six rows high over the
        // footer.
        m.size.1 = 8;
        let spots = [
            Spot::Index(0),
            Spot::Index(1),
            Spot::Check(1, 0),
            Spot::Check(1, 1),
            Spot::Index(2),
            Spot::Index(3),
        ];
        m.hits
            .extend(spots.into_iter().zip(1..).map(|(spot, y)| HitBox {
                y,
                x0: 2,
                x1: 60,
                spot,
            }));
        let half = crate::mission::page::half_page;
        half(&mut m, 1, ci_key);
        assert_eq!(at(&m), (3, None), "past both checks, three rows at least");
        half(&mut m, 1, ci_key);
        assert_eq!(at(&m), (3, None), "the last row stays");
        half(&mut m, -1, ci_key);
        assert_eq!(at(&m), (1, Some(0)), "up three rows, to the first check");
        half(&mut m, -1, ci_key);
        assert_eq!(at(&m), (1, None), "stopping at the list's top");
    }

    #[test]
    fn in_the_ci_view_j_and_k_go_through_a_pr_s_failed_checks() {
        let key = |k: &str| Key::parse(k).unwrap();
        let mut m = ci_mission();
        let at = |m: &Mission| (m.cursor, m.chosen_check());
        m.focus = Some(Focus::Filter);
        assert!(ci_key(&mut m, key("j")));
        assert_eq!(at(&m), (1, Some(0)));
        assert_eq!(m.focus, Some(Focus::Item), "the focus back on the items");
        ci_key(&mut m, key("j"));
        assert_eq!(at(&m), (1, Some(1)));
        ci_key(&mut m, key("j"));
        assert_eq!(at(&m), (3, None), "over the Passing heading to #13");
        ci_key(&mut m, key("j"));
        assert_eq!(at(&m), (3, None), "the last row stays");
        ci_key(&mut m, key("k"));
        assert_eq!(at(&m), (1, Some(1)), "back up to the last check's line");
        ci_key(&mut m, key("k"));
        ci_key(&mut m, key("k"));
        assert_eq!(at(&m), (1, None), "the PR's own row");
        // A look that finds the chosen check passing lets it go, and one
        // that drops another keeps it chosen, wherever it now is.
        m.ci_check = Some(("f".into(), "deploy\thttps://ci.example/2".into()));
        let checks = &mut m.snap.views[0].data.items[1].data["ci"]["checks"];
        checks.as_array_mut().unwrap().remove(0);
        assert_eq!(m.chosen_check(), Some(0), "the same check");
        let checks = &mut m.snap.views[0].data.items[1].data["ci"]["checks"];
        checks.as_array_mut().unwrap().pop();
        assert_eq!(m.chosen_check(), None, "its first shows");
        m.forget_side_elsewhere();
        assert_eq!(m.ci_check, None);
        // A failing PR last keeps its last check chosen.
        let mut m = ci_mission();
        m.snap.views[0].data.items.truncate(2);
        for _ in 0..3 {
            ci_key(&mut m, key("j"));
        }
        assert_eq!(at(&m), (1, Some(1)), "its last check stays chosen");
    }

    #[test]
    fn two_failed_checks_of_one_name_are_chosen_apart() {
        let key = |k: &str| Key::parse(k).unwrap();
        let mut m = ci_mission();
        let checks = &mut m.snap.views[0].data.items[1].data["ci"]["checks"];
        checks[1]["name"] = serde_json::json!("test");
        ci_key(&mut m, key("j"));
        ci_key(&mut m, key("j"));
        assert_eq!(m.chosen_check(), Some(1), "the second, by its own page");
        let item = m.chosen_item().cloned().unwrap();
        assert_eq!(
            with_check(item, 1).data["ci"]["check"]["url"],
            "https://ci.example/2"
        );
        // And two of one page, by their names.
        let checks = &mut m.snap.views[0].data.items[1].data["ci"]["checks"];
        checks[1]["name"] = serde_json::json!("deploy");
        checks[1]["url"] = checks[0]["url"].clone();
        ci_key(&mut m, key("k"));
        ci_key(&mut m, key("k"));
        ci_key(&mut m, key("j"));
        ci_key(&mut m, key("j"));
        assert_eq!(m.chosen_check(), Some(1), "the second, by its own name");
    }

    #[test]
    fn in_the_ci_view_the_menu_is_the_chosen_checks_and_its_keys_are_gone() {
        let key = |k: &str| Key::parse(k).unwrap();
        let mut m = ci_mission();
        for k in ["l", "o", "M-r", "v"] {
            assert!(!ci_key(&mut m, key(k)), "{k} is no key of the view's");
        }
        let repos_of = |_: &Path| Vec::new();
        let habit = |_: &str| Vec::new();
        let ctx = Ctx {
            tabs: &[],
            repos_of: &repos_of,
            home: PathBuf::from("/home"),
            habit: &habit,
            slack_reply: false,
            claude: false,
        };
        let item = m.snap.views[0].data.items[1].clone();
        let acts = |item: Item| -> Vec<Do> {
            choices::item_choices(&ID, &item, &[], &ctx)
                .into_iter()
                .map(|c| c.act)
                .collect()
        };
        let first = acts(with_check(item.clone(), 0));
        assert!(first.contains(&Do::ReadLog {
            repo: "acme/app".into(),
            job: "77".into(),
            name: "test".into(),
            line: Some(40),
        }));
        assert!(first.contains(&Do::Open(
            "https://github.com/acme/app/actions/runs/1/job/77".into()
        )));
        // A check with no Actions job has no log, and opens its own page.
        let second = acts(with_check(item, 1));
        assert!(!second.iter().any(|a| matches!(a, Do::ReadLog { .. })));
        assert!(second.contains(&Do::Open("https://ci.example/2".into())));

        // The app, which chooses no check, offers each one's.
        let menu_of = |item: &Item| choices::item_choices(&ID, item, &[], &ctx);
        let item = m.snap.views[0].data.items[1].clone();
        let menu = every_check(&item, menu_of(&with_check(item.clone(), 0)), &menu_of);
        for act in first.iter().chain(&second) {
            assert_eq!(menu.iter().filter(|c| c.act == *act).count(), 1, "{act:?}");
        }
    }

    /// The CI view as the source and `views::ci_sections` give it: #27
    /// failing two checks, each with its failing step read, #19
    /// running and #13 passing.
    fn ci_view() -> View {
        let step = |first: u64, lines: &[&str], why_at: u64| {
            serde_json::json!({ "name": "cargo test", "first": first, "lines": lines,
                "whyAt": why_at, "why": lines[why_at as usize] })
        };
        let failing = Item::new("f", "#27 Cache the images").data(serde_json::json!({ "ci": {
            "number": 27, "repo": "acme/app", "branch": "cache", "state": "failing",
            "failed": 2, "total": 9,
            "checks": [
                { "name": "test (ubuntu)", "job": "11", "run": "8812", "secs": 252,
                  "why": "test result: FAILED", "url": "https://github.com/acme/app/actions/runs/8812/job/11",
                  "step": step(40, &["Run cargo test", "running 3 tests", "test result: FAILED", "Error: exit 101"], 2) },
                { "name": "clippy", "job": "12", "run": "8812", "secs": 30,
                  "why": "error: unused variable", "url": "https://github.com/acme/app/actions/runs/8812/job/12",
                  "step": step(7, &["Run cargo clippy", "error: unused variable"], 1) },
            ],
        } }));
        let progress = |id: &str, title: &str, state: &str, detail: &str, n: u64| {
            Item::new(id, title)
                .detail(detail)
                .data(serde_json::json!({ "ci": {
                "number": n, "repo": "acme/app", "state": state } }))
        };
        let items = views::ci_sections(&[
            failing,
            progress(
                "r",
                "#19 Image cache",
                "running",
                "4 of 5 passed, 1 running",
                19,
            ),
            progress("p", "#13 Docs", "passing", "9/9", 13),
        ]);
        list_view(crate::mission::ci_view::ID, "CI", items)
    }

    #[test]
    fn the_ci_view_heads_its_sections_and_shows_the_chosen_check_s_step_beside() {
        let mut working = tab(6, "cache");
        working.pr = Some(27);
        working.pr_repo = Some("acme/app".into());
        let mut m = mission(vec![working], vec![ci_view()]);
        m.view = 1;
        m.cursor = 1;
        let mut lines = Vec::new();
        let mut hits = Vec::new();
        ci_rows(&m.snap.views[0], 160, 21, &m, &mut lines, &mut hits);
        let text = texts(&lines);
        assert!(
            text[0].starts_with(" FAILING") && text[0].contains("1 │"),
            "{}",
            text[0]
        );
        assert!(
            text[1].contains("✕ #27 Cache the images") && text[1].contains("tab 6 │"),
            "{}",
            text[1]
        );
        assert!(
            text[2].contains("acme/app · cache · 2 of 9 failed"),
            "{}",
            text[2]
        );
        assert!(
            text[3].contains("✕ test (ubuntu)  test result: FAILED"),
            "{}",
            text[3]
        );
        assert!(
            text[4].contains("✕ clippy  error: unused variable"),
            "{}",
            text[4]
        );
        assert!(text[6].starts_with(" RUNNING"), "{}", text[6]);
        assert!(
            text[7].contains("#19 Image cache")
                && text[7].contains("4 of 5 passed, 1 running  no tab"),
            "{}",
            text[7]
        );
        assert!(text[7].contains("no tab"), "{}", text[7]);
        assert!(
            text[9].starts_with(" PASSING")
                && text[10].contains("✓ #13 Docs")
                && text[10].contains("9/9  no tab")
        );
        // The pane: the first check's step, numbered as in its log, the
        // line that says why marked, then the other check's line.
        assert!(text[0].contains("│ test (ubuntu)"), "{}", text[0]);
        assert!(
            text[1].contains("#27 · run 8812 · 4m 12s · the failing step, cargo test"),
            "{}",
            text[1]
        );
        assert!(text[3].contains("│  40 Run cargo test"), "{}", text[3]);
        assert!(text[5].contains("│ ▶42 test result: FAILED"), "{}", text[5]);
        let marked = lines[5].spans.iter().find(|s| s.content == "▶").unwrap();
        assert_eq!(marked.style.bg, Some(Tone::Failed.tint(&Theme::DARK)));
        assert!(text[8].contains("┄┄┄"), "{}", text[8]);
        assert!(text[9].contains("✕ clippy"), "{}", text[9]);
        assert!(
            text[10].contains("▶8 error: unused variable"),
            "{}",
            text[10]
        );
        assert!(
            hits.iter().any(|h| h.y == 4 && h.spot == Spot::Check(1, 1)),
            "a failed check's line is a click"
        );
    }

    #[test]
    fn the_ci_view_draws_on_a_screen_with_room_for_almost_nothing() {
        let mut m = mission(Vec::new(), vec![ci_view()]);
        m.view = 1;
        m.cursor = 1;
        for rows in 0..4 {
            let mut lines = Vec::new();
            let mut hits = Vec::new();
            ci_rows(&m.snap.views[0], 100, rows, &m, &mut lines, &mut hits);
        }
    }

    #[test]
    fn the_chosen_check_is_the_one_beside_and_a_narrow_screen_puts_it_under() {
        let mut m = mission(Vec::new(), vec![ci_view()]);
        m.view = 1;
        m.cursor = 1;
        m.ci_check = Some((
            "f".into(),
            "clippy\thttps://github.com/acme/app/actions/runs/8812/job/12".into(),
        ));
        let mut lines = Vec::new();
        let mut hits = Vec::new();
        ci_rows(&m.snap.views[0], 100, 30, &m, &mut lines, &mut hits);
        let text = texts(&lines);
        assert!(text[1].contains("no tab"), "{}", text[1]);
        let under = text
            .iter()
            .position(|l| l.contains("  clippy"))
            .expect("its pane");
        assert!(under > 10, "under the list: {text:?}");
        assert!(text[under + 1].contains("#27 · run 8812 · 30s"), "{text:?}");
        assert!(
            text.iter().any(|l| l.contains("▶8 error: unused variable")),
            "{text:?}"
        );
        assert!(
            text.iter().any(|l| l.contains("▶42 test result: FAILED")),
            "the other check's line under it: {text:?}"
        );
    }

    #[test]
    fn a_train_is_a_run_of_its_own_and_each_run_says_what_it_means_for_landing() {
        let failing = Item::new("f", "#2027 sidebar header").data(serde_json::json!({ "ci": {
            "number": 2027, "repo": "acme/switchboard", "state": "failing",
            "failed": 2, "total": 9,
            "landing": "Switchboard's merge queue, 3rd in Switchboard's queue",
        } }));
        let github = Item::new("g", "#208 billing page")
            .detail("4 of 5 passed, 1 running")
            .data(serde_json::json!({ "ci": {
                "number": 208, "repo": "acme/web-app", "state": "running",
                "landing": "GitHub's merge queue, 3rd",
            } }));
        let train = Item::new("train:/r:ci/train-3", "train 3 #2040 + #219")
            .detail("testing")
            .data(serde_json::json!({ "ci": {
                "number": 0, "repo": "acme/switchboard", "state": "running", "train": true,
                "landing": "Switchboard's merge queue",
            } }));
        let stuck = Item::new("train:/r:ci/train-5", "train 5 #31")
            .detail("passed, merge failed 2 times")
            .data(serde_json::json!({ "ci": {
                "number": 0, "repo": "acme/switchboard", "state": "failing", "train": true,
                "branch": "ci/train-5", "landing": "Switchboard's merge queue",
            } }));
        let items = views::ci_sections(&[failing, github, train, stuck]);
        let mut m = mission(
            Vec::new(),
            vec![list_view(crate::mission::ci_view::ID, "CI", items)],
        );
        m.view = 1;
        let text = texts(&crate::mission::render::screen(&m, 200, 30).0);
        let line = |words: &str| {
            text.iter()
                .position(|l| l.contains(words))
                .unwrap_or_else(|| panic!("{words}: {text:#?}"))
        };
        assert!(
            text[line("#2027 sidebar header") + 1]
                .contains("2 of 9 failed · Switchboard's merge queue, 3rd")
        );
        assert!(
            text[line("#208 billing page") + 1]
                .contains("web-app · GitHub's merge queue, 3rd · 4 of 5 passed")
        );
        assert!(
            text[line("train 5 #31") + 1].contains("passed, merge failed 2 times"),
            "{text:#?}"
        );
        let at = line("train 3 #2040 + #219");
        assert!(
            text[at + 1].contains("switchboard · Switchboard's merge queue · testing"),
            "{text:#?}"
        );
    }
}
