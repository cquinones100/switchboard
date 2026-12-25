//! The Work map (`MissionView`), M-j's picker: a row for each open tab
//! and each worktree of the tabs' repositories with where its PR stands
//! (`views::work_map`), found too by what the tabs' panes show
//! (`pane_search`, searched off the task as the filter is typed); each
//! row's menu its tab, its diff and lazygit; and the reads of the
//! repositories' worktrees and of `wt-revive` it and Reopen list from. A
//! frontend on the computer has it as a view of mission control's too, which
//! the macOS app draws (board 269); a terminal has the picker alone.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::choices::{Choice, Ctx, Do, choice, target_choices};
use super::mission_view::{Asking, Canvas, MissionView};
use super::view_acts::{Facts, Whole};
use super::views::{self, Folds, Group, Scope, View, ViewId};
use super::{Mission, MissionEvent};
use crate::items::{Item, Target, ViewData};
use crate::mission::MissionState;
use crate::mux::server::{ClientId, Event, Server};
use crate::sources::Sources;
use crate::ui::kit::Tone;
use crate::{paths, settings, util};

/// How often the worktrees of the tabs' repositories are read again while
/// Reopen (or M-j's picker) is wanted.
const WORKTREES_EVERY: Duration = Duration::from_secs(60);
/// How long `wt-revive --json` may take before the look is given up.
const REVIVED_TIMEOUT: Duration = Duration::from_secs(30);

/// M-j's picker: every piece of work in your repositories.
pub const ID: ViewId = ViewId::new("work-map");

pub struct WorkMapView;

impl MissionView for WorkMapView {
    /// The Tabs view's.
    fn whole_acts(&self, _items: &[Item], _shown: &[Item], f: &Facts) -> Vec<(String, Whole)> {
        super::tabs_view::whole_acts(f)
    }

    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Work map"
    }

    /// The Map, in the grouped bar.
    fn bar_title(&self) -> &'static str {
        "Map"
    }

    fn about(&self) -> &'static str {
        "every piece of work in your repositories"
    }

    fn detail(&self) -> &'static str {
        "M-j's picker: a row for each open tab, with its ticket and where its PR stands. Enter goes to it."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "worktree"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Work, 4)
    }

    /// A terminal has it in M-j's picker alone, and M-p's commands are the
    /// same for every client, so it has none there.
    fn in_palette(&self) -> bool {
        false
    }

    /// Listed in M-j's picker, and where it is asked for by name, as the
    /// core protocol's frontends do; there it is loading until the worktrees
    /// were read, without which each tab would be in no repository.
    fn data(&self, s: &mut Server, asking: &Asking<'_>) -> Option<ViewData> {
        if !asking.picker && !asking.keeps(ID) {
            return None;
        }
        let state = s.part::<MissionState>();
        let has_read =
            !state.worktrees.is_empty() || (state.worktrees_at.is_some() && !state.worktrees_busy);
        Some(ViewData {
            items: asking.work_map.get_or_init(|| s.work_map_rows()).clone(),
            empty: Some(views::work_map_empty()),
            at: (asking.picker || has_read).then_some(1),
            ..ViewData::default()
        })
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        let items = view.data.items.iter().filter(|i| !views::is_header(i));
        (items.count(), Tone::Dim)
    }

    /// With a filter, M-j's picker finds tabs by what their panes show too:
    /// what the search for this text found, or while it runs, what the last
    /// one found that still holds it.
    fn filtered(&self, m: &Mission, v: &View, text: &str, folds: &Folds) -> Option<View> {
        if !searches_panes(m, text) {
            return None;
        }
        let found = match &m.panes_found {
            Some((was, found)) if *was == text => found.clone(),
            Some((_, found)) => super::pane_search::narrowed(found, text),
            None => std::collections::HashMap::new(),
        };
        let mut shown = views::shown(v, "", m.scope, folds);
        shown.data.items = super::pane_search::found_items(&v.data.items, text, &found);
        Some(shown)
    }

    /// M-j's picker lists rows to pick, with no repository's heading for
    /// Enter to land on.
    fn order(&self, m: &Mission, items: &mut Vec<Item>) {
        if m.picker {
            items.retain(|i| !views::is_repo_heading(i));
        }
    }

    /// What the panes show searched for the picker's filter, off the task.
    fn every_prepare(
        &self,
        s: &mut Server,
        client: ClientId,
        m: &mut Mission,
    ) -> Option<super::mission_view::Then> {
        let text = m
            .filter
            .as_ref()
            .map(|f| f.typed().trim().to_lowercase())
            .unwrap_or_default();
        s.search_panes(client, m, &text);
        None
    }

    fn while_shown(&self, s: &mut Server) {
        s.mission_worktrees(false);
        s.mission_revived(false);
    }

    fn came_to(&self, s: &mut Server) {
        s.mission_worktrees(true);
        s.mission_revived(true);
        s.work_out_landing();
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        super::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
    }

    /// Its tab, or a tab opened there resuming its Claude, then its diff
    /// and lazygit (in the tab's pane's place, or for work no tab is in, in
    /// a tab of their own there), removing merged work, and copying its
    /// directory.
    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        let all = target_choices(item, ctx);
        let (copy, first): (Vec<Choice>, Vec<Choice>) =
            all.into_iter().partition(|c| matches!(c.act, Do::Copy(_)));
        let mut out = first;
        match &item.target {
            Target::Tab(t) => {
                if let Some((pane, text)) = super::pane_search::match_of(item) {
                    out.push(choice(
                        'f',
                        "Go to the match",
                        Do::GoToMatch {
                            tab: *t,
                            pane,
                            text,
                        },
                    ));
                }
                out.push(choice('d', "Its diff (M-d)", Do::Diff(*t)));
                out.push(choice('L', "lazygit", Do::Lazygit(*t)));
            }
            Target::Dir(d) => {
                let tool = |lazygit| Do::ToolIn {
                    dir: d.clone(),
                    lazygit,
                };
                out.push(choice('d', "Its diff (M-d)", tool(false)));
                out.push(choice('L', "lazygit", tool(true)));
            }
            Target::Url(_) | Target::None => {}
        }
        let merged = item.data.get("merged").and_then(Value::as_bool) == Some(true);
        if let (true, Target::Dir(d)) = (merged, &item.target) {
            out.push(choice(
                'x',
                "Remove this merged worktree",
                Do::RemoveWorktree(d.clone()),
            ));
        }
        out.extend(copy);
        out
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }
}

/// Whether M-j's picker searches what the panes show for this filter.
pub(crate) fn searches_panes(m: &Mission, text: &str) -> bool {
    m.picker
        && m.scope == Some(Scope::Tabs)
        && !text.is_empty()
        && settings::is_on(settings::Key::TAB_SEARCH_PANES)
}

/// What a search of the panes found, for client `client`'s filter `text`.
pub(crate) fn panes_searched(
    s: &mut Server,
    client: ClientId,
    text: String,
    found: std::collections::HashMap<crate::mux::TabId, super::pane_search::Found>,
) {
    if let Some(c) = s.clients.get_mut(&client) {
        c.dirty = true;
    }
    if let Some(m) = s.mission_mut(client) {
        m.panes_searching = None;
        m.panes_found = Some((text, found));
        m.taken_at = None;
    }
}

impl Server {
    /// The Work map's rows: every open tab and every worktree of the tabs'
    /// repositories, with where its PR stands.
    pub(crate) fn work_map_rows(&self) -> Vec<Item> {
        let tabs = self.sidebar_all_tabs();
        let state = self.part::<MissionState>();
        let trees: Vec<views::Worktree> = state.worktrees.values().flatten().cloned().collect();
        let sources = self.part::<Sources>();
        let pr_of = |p: &Path| sources.untabbed_pr(p).cloned();
        let facts = views::MapFacts {
            landings: state.landings.clone(),
            counts: state.counts.clone(),
            now_secs: util::now_ms() / 1000,
        };
        views::work_map(&tabs, &trees, &state.revived, &pr_of, &facts)
    }

    /// Counts the branch of the work chosen in the Work map a client draws
    /// itself, as Reopen counts its chosen worktree's, then again each
    /// branch counted before that has moved since, as its node goes on
    /// saying what is left to push.
    pub(crate) fn work_map_count(&mut self, item: Option<&str>) {
        let rows = self.work_map_rows();
        let trees = |i: &Item| i.data["tree"].as_str().map(PathBuf::from);
        let chosen = rows.iter().find(|i| Some(i.id.as_str()) == item);
        let counts = &self.part::<MissionState>().counts;
        let counted = rows.iter().filter_map(trees);
        let counted: Vec<PathBuf> = counted.filter(|t| counts.contains_key(t)).collect();
        for tree in chosen.and_then(trees).into_iter().chain(counted) {
            self.count_worktree(tree);
        }
    }

    // ── The Work map's sources ──────────────────────────────────────────────

    /// Has the worktrees read once for a frontend that lists the Work map,
    /// which says how many tabs there need you before it is ever in front.
    pub(crate) fn worktrees_known(&mut self) {
        if self.part::<MissionState>().worktrees_at.is_none() {
            self.mission_worktrees(false);
        }
    }

    /// Reads the worktrees of the tabs' repositories again, in the
    /// background, unless a read is under way or one was made within
    /// `WORKTREES_EVERY` (`now` asks regardless of the time).
    pub(crate) fn mission_worktrees(&mut self, now: bool) {
        let state = self.part::<MissionState>();
        if state.worktrees_busy
            || (!now
                && state
                    .worktrees_at
                    .is_some_and(|at| at.elapsed() < WORKTREES_EVERY))
            || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        let mut mains: Vec<PathBuf> = Vec::new();
        for tab in self.sidebar_all_tabs() {
            let Some(path) = tab.path else {
                continue;
            };
            let Some((_, common)) = crate::sources::landing::git_of(&path) else {
                continue;
            };
            let main = if common.file_name().is_some_and(|n| n == ".git") {
                common.parent().map(Path::to_path_buf)
            } else {
                None
            };
            if let Some(main) = main.filter(|m| !mains.contains(m)) {
                mains.push(main);
            }
        }
        let state = self.part_mut::<MissionState>();
        (state.worktrees_busy, state.worktrees_at) = (true, Some(Instant::now()));
        let tx = self.tx.clone();
        // Every repository the map heads: the tabs', and those only worktrees
        // with no tab are known in.
        let mut heads = mains.clone();
        for r in &self.part::<MissionState>().revived {
            if !r.repo.as_os_str().is_empty() && !heads.contains(&r.repo) {
                heads.push(r.repo.clone());
            }
        }
        tokio::task::spawn_blocking(move || {
            let mut found = std::collections::HashMap::new();
            let mut landings = std::collections::HashMap::new();
            for main in heads {
                // How it lands, as repos.json sets it.
                let lands = crate::repos::lands_known(&main)
                    .map(|way| format!("lands through a PR, by {}", way.label()));
                if let Some(lands) = lands {
                    landings.insert(main, lands);
                }
            }
            for main in mains {
                let out = util::output_of(
                    std::process::Command::new("git")
                        .arg("-C")
                        .arg(&main)
                        .args(["worktree", "list", "--porcelain"]),
                );
                if let Ok(out) = out {
                    let text = String::from_utf8_lossy(&out.stdout);
                    // Never someone else's PR, which no Claude is started
                    // in (src/trust.rs), by its path alone.
                    let trees = views::parse_worktrees(&main, &text)
                        .into_iter()
                        .filter(|w| !crate::trust::in_review_dir(&w.path))
                        .collect();
                    found.insert(main.clone(), trees);
                }
            }
            let _ = tx.send(Event::to::<MissionState>(MissionEvent::Worktrees(
                found, landings,
            )));
        });
    }

    /// Asks for the worktrees no tab is in that are known elsewhere: what
    /// `switchboard wt-revive --json` prints, one JSON row a line, as the
    /// daemon read bin/wt-revive. Until that command gives rows, the map
    /// has the worktrees of the tabs' repositories alone.
    pub(crate) fn mission_revived(&mut self, now: bool) {
        let state = self.part::<MissionState>();
        if state.revived_busy
            || (!now
                && state
                    .revived_at
                    .is_some_and(|at| at.elapsed() < WORKTREES_EVERY))
            || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        let Ok(exe) = crate::util::exe() else {
            return;
        };
        let state = self.part_mut::<MissionState>();
        (state.revived_busy, state.revived_at) = (true, Some(Instant::now()));
        let tx = self.tx.clone();
        // A look that fails keeps the rows the last one gave, and one that
        // hangs is given up (and ended) after REVIVED_TIMEOUT, as the daemon
        // gave bin/wt-revive 30 seconds, so the next look can start.
        tokio::spawn(async move {
            let mut cmd = tokio::process::Command::new(exe);
            cmd.arg("wt-revive").arg("--json").arg(paths::home());
            let rows: Option<Vec<views::Revived>> =
                crate::util::run_async(&mut cmd, Some(REVIVED_TIMEOUT))
                    .await
                    .ok()
                    .map(|o| {
                        String::from_utf8_lossy(&o.stdout)
                            .lines()
                            .filter_map(|l| serde_json::from_str(l).ok())
                            .collect()
                    });
            let _ = tx.send(Event::to::<MissionState>(MissionEvent::Revived(rows)));
        });
    }

    /// Searches what the open tabs' panes show for M-j's picker's filter
    /// (`tab_search_panes`), off the server's task: each pane's screen and
    /// the last `tab_search_lines` of its scrollback copied as plain lines
    /// (a pane parked behind a tool left out),
    /// a copy kept while its pane's output stands. One search runs at a
    /// time; the filter typed on while it runs is searched for once it
    /// answers.
    pub(crate) fn search_panes(&mut self, client: ClientId, m: &mut Mission, text: &str) {
        if !searches_panes(m, text) {
            m.panes_found = None;
            m.pane_copies.clear();
            return;
        }
        let searched = m.panes_found.as_ref().is_some_and(|(was, _)| was == text);
        if searched || m.panes_searching.is_some() {
            return;
        }
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let lines = super::pane_search::lines_setting(
            settings::cached(settings::Key::TAB_SEARCH_LINES).as_ref(),
        );
        let mut copies = Vec::new();
        let mut kept = std::collections::HashMap::new();
        for (id, slot) in self.searchable_panes() {
            let version = slot.pane.version();
            let copied = match m.pane_copies.get(&id) {
                Some((v, n, copy)) if *v == version && *n == lines => copy.clone(),
                _ => {
                    std::sync::Arc::new(slot.pane.text(lines).lines().map(str::to_string).collect())
                }
            };
            kept.insert(id, (version, lines, copied.clone()));
            copies.push(super::pane_search::Copied {
                tab: slot.tab,
                pane: id,
                lines: copied,
            });
        }
        m.pane_copies = kept;
        m.panes_searching = Some(text.to_string());
        let text = text.to_string();
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let found = super::pane_search::search(&copies, &text);
            let _ = tx.send(Event::to::<MissionState>(MissionEvent::PanesSearched {
                client,
                text,
                found,
            }));
        });
    }
}
