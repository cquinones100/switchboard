//! The Reopen view (`MissionView`): the closings and past sessions the
//! usage part keeps and the worktrees no tab has open, each row's menu,
//! and the chosen row's last screen and branch counted for its pane; as
//! board 18 draws it and board 45 lays it
//! out, new with the port: the rows under their day's label, each two lines, its
//! kind's chip (`tab`, `session`), its name bold, its directory dim, what
//! became of its work as a chip and when at the right edge, then its last
//! prompt; and under the list the chosen row's pane: its name and facts,
//! what reopening brings back, and its last screen as its last lines of
//! text in a box (`Shape::Screen`, `ui::images::screen`) with when it was opened and
//! closed and its turns beside it. Under `PANE_AT` columns the pane shows
//! over the list while `i` holds it there.
//!
//! Drawing reads only the snapshot: the rows' `reopen` data
//! (src/usage/reopen.rs) and the chosen row's last screen as the server
//! read it (`Snapshot::reopen_shot`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ratatui::style::Style;
use ratatui::text::Span;
use serde_json::Value;

use super::reopen::Kind;
use super::{Usage, ViewKind};
use crate::items::{Item, ViewData};
use crate::mission::MissionState;
use crate::mission::choices::Ctx;
use crate::mission::choices::{Choice, Do, choice};
use crate::mission::mission_view::{Asking, Canvas, Hints, MissionView};
use crate::mission::render::{Image, Shape};
use crate::mission::views::{self, Group, View, ViewId};
use crate::mission::{HitBox, Mission, MissionEvent, Spot};
use crate::mux::server::{ClientId, Event, Server};
use crate::sidebar::render::Line;
use crate::sidebar::text::{self, width};
use crate::sources::Sources;
use crate::ui::kit::{self, Col, Tone};
use crate::ui::when::{self, Said};
use crate::usage::reopen;
use crate::{paths, settings};

/// Closed tabs, past sessions and worktrees with no tab.
pub const ID: ViewId = ViewId::new("reopen");

/// The key its merged worktrees are shown under in a client's
/// `Folds::merged_open`, beside the Work map's repositories.
pub const MERGED_OPEN: &str = "reopen";

/// Its `m` menu's options: only tabs, only sessions, both.
/// The merged worktrees' row's Show them or Hide them.
const SHOW_MERGED: &str = "show-merged";
const TABS: &str = "tabs";
const SESSIONS: &str = "sessions";
const BOTH: &str = "both";

pub struct ReopenView;

impl MissionView for ReopenView {
    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Reopen"
    }

    fn about(&self) -> &'static str {
        "closed tabs, past sessions and worktrees with no tab"
    }

    fn detail(&self) -> &'static str {
        DETAIL
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "tabs", "claude", "reopen"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Work, 5)
    }

    /// The closings and past sessions the part keeps, then the worktrees
    /// no tab has open; M-o's picker lists it with the view turned off too.
    fn data(&self, s: &mut Server, asking: &Asking<'_>) -> Option<ViewData> {
        if !settings::is_on(settings::Key::VIEW_REOPEN) && !asking.picker {
            return None;
        }
        let mut d = s.part::<Usage>().view(ViewKind::Reopen);
        d.items.extend(reopen::worktrees(
            asking.work_map.get_or_init(|| s.work_map_rows()),
        ));
        // The worktrees a tab has open, with its PR's address.
        let (trees, sources) = (&s.part::<MissionState>().worktrees, s.part::<Sources>());
        let tabbed: Vec<(PathBuf, Option<String>)> = s
            .sidebar_all_tabs()
            .into_iter()
            .filter_map(|t| {
                let path = t.path.as_ref()?;
                let tree = trees
                    .values()
                    .flatten()
                    .filter(|w| !w.main && path.starts_with(&w.path))
                    .max_by_key(|w| w.path.as_os_str().len())?;
                let url = settings::is_on(settings::Key::GITHUB)
                    .then(|| {
                        let (n, repo) = (s.tab_pr(t.id)?, s.tab_pr_repo(t.id)?);
                        Some(format!("https://github.com/{repo}/pull/{n}"))
                    })
                    .flatten();
                Some((tree.path.clone(), url))
            })
            .collect();
        let pr_of = |p: &Path| sources.untabbed_pr(p).map(|pr| pr.url.clone());
        reopen::mark_sessions(&mut d.items, &tabbed, &pr_of);
        d.at.get_or_insert(1);
        Some(d)
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        let items = view.data.items.iter().filter(|i| !views::is_header(i));
        (items.count(), Tone::Dim)
    }

    fn grouped(&self) -> bool {
        true
    }

    fn hints(&self, v: &View, _m: &Mission) -> Hints {
        if shown(v) {
            Hints {
                enter: "reopen, forget",
                menu: "view actions: tabs or sessions only",
                ..Hints::default()
            }
        } else {
            Hints::default()
        }
    }

    /// A filter shows the merged worktrees it matches, as the Work map
    /// unfolded its matches while filtering; M-o's picker lists rows to
    /// pick, with no day's heading for Enter to land on.
    fn order(&self, m: &Mission, items: &mut Vec<Item>) {
        let filtered = m
            .filter
            .as_ref()
            .is_some_and(|f| !f.typed().trim().is_empty());
        let merged = m.folds.merged_open.contains(MERGED_OPEN) || filtered;
        reopen::fold_merged(items, merged);
        reopen::keep(items, m.reopen_kind);
        if m.picker {
            items.retain(|i| !views::is_header(i));
        }
    }

    /// Its past sessions arrive after the closings.
    fn follows_chosen(&self, _m: &Mission) -> bool {
        true
    }

    /// Its closings whenever mission control is open, for its count on
    /// the bar.
    fn while_open(&self, s: &mut Server, picker: bool) {
        if settings::is_on(settings::Key::VIEW_REOPEN) || picker {
            s.with(|p: &mut Usage, ctx| p.want_view(ctx, ViewKind::Reopen));
        }
    }

    /// Its closings, for a client that draws its own views, which has no
    /// `while_open`, its past sessions, and the worktrees.
    fn while_shown(&self, s: &mut Server) {
        s.with(|p: &mut Usage, ctx| {
            p.want_view(ctx, ViewKind::Reopen);
            p.want_past_sessions(ctx);
        });
        s.mission_worktrees(false);
        s.mission_revived(false);
    }

    fn came_to(&self, s: &mut Server) {
        s.mission_worktrees(true);
        s.mission_revived(true);
    }

    /// The chosen row brings its last screen.
    fn moves_prepare(&self, v: &View) -> bool {
        shown(v)
    }

    fn extras(&self, s: &mut Server, m: &mut Mission) {
        s.reopen_extras(m);
    }

    /// The chosen worktree's branch counted.
    fn before_draw(&self, s: &mut Server, client: ClientId) {
        s.reopen_count(client);
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        if shown(v) {
            board(v, c.cols, c.rows, m, c.lines, c.hits, c.meters);
        } else {
            crate::mission::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
        }
    }

    fn alone_label(
        &self,
        _m: &Mission,
        cols: usize,
        chosen: Option<&Item>,
    ) -> Option<&'static str> {
        (cols < PANE_AT && chosen.is_some_and(|i| reopen::of(i).is_some()))
            .then_some("Show what reopening it brings back")
    }

    fn item_choices(&self, item: &Item, _ctx: &Ctx<'_>) -> Vec<Choice> {
        reopen_choices(item)
    }

    /// The merged worktrees' row shown or folded.
    fn act(&self, s: &mut Server, client: ClientId, _item: &str, act: &str) -> Option<String> {
        if act != SHOW_MERGED {
            return None;
        }
        let mut m = s.take_mission(client)?;
        m.folds.merged(MERGED_OPEN);
        m.taken_at = None;
        s.put_mission(client, m);
        s.mission_prepare(client);
        s.mission_redraw();
        None
    }

    fn view_acts(&self, _s: &Server, m: &Mission) -> Vec<(String, &'static str)> {
        [
            ("Show only tabs", Kind::Tabs, TABS),
            ("Show only sessions", Kind::Sessions, SESSIONS),
            ("Show both tabs and sessions", Kind::Both, BOTH),
        ]
        .into_iter()
        .filter(|(_, kind, _)| m.reopen_kind != *kind)
        .map(|(label, _, act)| (label.to_string(), act))
        .collect()
    }

    fn view_act(&self, s: &mut Server, client: ClientId, act: &str) {
        let kind = match act {
            TABS => Kind::Tabs,
            SESSIONS => Kind::Sessions,
            BOTH => Kind::Both,
            _ => return,
        };
        if let Some(m) = s.mission_mut(client) {
            m.reopen_kind = kind;
            m.cursor = 0;
            m.taken_at = None;
        }
    }
}

const DETAIL: &str = "The tabs closed and the Claude sessions of the last two weeks no tab runs, one row a conversation, newest first by day, with what became of the work and the chosen one's last screen; then the worktrees no tab has open, a line each with where its PR stands, the merged ones folded. Enter opens the row's menu: reopen a tab where it was, resume a session in a new tab, or open a tab in a worktree, and remove a worktree after asking; m shows only tabs or only sessions. Settings' \"Reopen\" (view_reopen).";

impl Server {
    /// The Reopen view's chosen row's last screen, read from its small file
    /// once and kept while it stays chosen.
    fn reopen_extras(&mut self, m: &mut Mission) {
        let name = m
            .current()
            .filter(|v| v.id == ID)
            .and_then(|_| m.chosen_item())
            .and_then(crate::usage::reopen::of)
            .and_then(|r| r["screen"].as_str())
            .map(str::to_string);
        let Some(name) = name else {
            m.snap.reopen_shot = None;
            return;
        };
        let kept = self
            .part::<MissionState>()
            .reopen_shot
            .as_ref()
            .filter(|(n, _)| *n == name)
            .map(|(_, shot)| shot.clone());
        let shot = kept.or_else(|| {
            let shot = std::sync::Arc::new(crate::usage::shots::read(&paths::state_dir(), &name)?);
            self.part_mut::<MissionState>().reopen_shot = Some((name, shot.clone()));
            Some(shot)
        });
        m.snap.reopen_shot = shot;
    }

    /// Counts, in the background, the branch of Reopen's chosen worktree
    /// against its default branch and its upstream, for its commits' chip
    /// and its pane: only with Reopen in front, once
    /// for each commit it is at (read from git's files, so moving back to
    /// a row counted starts nothing), one count at a time, so the cursor
    /// running down the rows counts the one it settles on.
    pub(crate) fn reopen_count(&mut self, client: ClientId) {
        let Some(m) = self
            .clients
            .get(&client)
            .and_then(|c| c.overlays.find::<Mission>())
        else {
            return;
        };
        if m.current().is_none_or(|v| v.id != ID) {
            return;
        }
        let Some(tree) = m
            .chosen_item()
            .filter(|i| reopen::kind_of(i) == reopen::WORKTREE)
            .and_then(reopen::dir_of)
            .map(Path::to_path_buf)
        else {
            return;
        };
        self.count_worktree(tree);
    }

    /// Counts a worktree's branch, unless it was at the commit it is at now
    /// or another is being counted.
    pub(crate) fn count_worktree(&mut self, tree: PathBuf) {
        if self.part::<MissionState>().counting.is_some()
            || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        let Some(head) = crate::tabs::git::head_commit(&tree) else {
            return;
        };
        let upstream_at = |r: &str| watched_at(&tree, r);
        let counts = &self.part::<MissionState>().counts;
        if !views::needs_count(counts, &tree, &head, &upstream_at) {
            return;
        }
        self.part_mut::<MissionState>().counting = Some(tree.clone());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let counts = count_branch(&tree, head);
            let _ = tx.send(Event::to::<MissionState>(MissionEvent::Counted(
                tree, counts,
            )));
        });
    }
}

/// A Reopen row's menu, by its kind (boards 71 to 74).
fn reopen_choices(item: &Item) -> Vec<Choice> {
    use reopen::{MERGED, SESSION, WORKTREE};
    let r = reopen::of(item).cloned().unwrap_or_default();
    let dir = reopen::dir_of(item).map(Path::to_path_buf);
    let copy_dir = |out: &mut Vec<Choice>| {
        if let Some(d) = &dir {
            out.push(choice(
                'y',
                "Copy its directory",
                Do::Copy(d.to_string_lossy().into_owned()),
            ));
        }
    };
    let tool = |lazygit| dir.clone().map(|dir| Do::ToolIn { dir, lazygit });
    let mut out = Vec::new();
    match reopen::kind_of(item) {
        SESSION => {
            out.push(choice(
                'r',
                "Resume it in a new tab",
                Do::ResumeSession(item.id.clone()),
            ));
            // Its diff in the worktree it ended in (`mark_sessions`, only
            // one git still lists), which may not be the folder it resumes
            // from; else in that folder.
            let ended = r["diffDir"].as_str().filter(|d| !d.is_empty());
            let diff = match ended {
                Some(d) => Some(Do::ToolIn {
                    dir: PathBuf::from(d),
                    lazygit: false,
                }),
                None => tool(false),
            };
            if let Some(diff) = diff {
                out.push(choice('d', "Open its diff in a tab", diff));
            }
            if let Some(url) = r["prUrl"].as_str() {
                out.push(choice(
                    'p',
                    "Open its PR here",
                    Do::ReadHere(url.to_string()),
                ));
            }
            out.push(choice(
                's',
                "Copy its session ID",
                Do::Copy(item.id.clone()),
            ));
            copy_dir(&mut out);
            if let Some(tree) = r["worktree"].as_str() {
                out.push(choice(
                    'x',
                    "Remove its worktree…",
                    Do::RemoveWorktree(PathBuf::from(tree)),
                ));
            }
        }
        WORKTREE => {
            if let Some(d) = &dir {
                out.push(choice(
                    'o',
                    "Open a tab here and resume its Claude",
                    Do::OpenHere(d.clone()),
                ));
            }
            if let (Some(diff), Some(lazygit)) = (tool(false), tool(true)) {
                out.push(choice('d', "Open its diff in a tab", diff));
                out.push(choice('L', "Open lazygit in a tab", lazygit));
            }
            copy_dir(&mut out);
            if let Some(d) = &dir {
                out.push(choice(
                    'x',
                    "Remove the worktree…",
                    Do::RemoveWorktree(d.clone()),
                ));
            }
        }
        MERGED => {
            let trees: Vec<PathBuf> = r["trees"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().map(PathBuf::from))
                .collect();
            let label = if r["shown"].as_bool() == Some(true) {
                "Hide them"
            } else {
                "Show them"
            };
            out.push(choice(
                's',
                label,
                Do::View {
                    view: ID,
                    item: item.id.clone(),
                    act: SHOW_MERGED,
                },
            ));
            let n = trees.len();
            let label = if n == 1 {
                "Remove it…".to_string()
            } else {
                format!("Remove all {n}…")
            };
            out.push(choice('x', label, Do::RemoveWorktrees(trees)));
        }
        _ => {
            let key = crate::mission::choices::text(&item.data, "/closed/key");
            let key = if key.is_empty() {
                item.id.as_str()
            } else {
                key
            };
            let shell = item.data.get("session").is_none_or(Value::is_null);
            let sealed = crate::mission::choices::text(&item.data, "/reopen/sealed");
            out.push(choice(
                'r',
                if !sealed.is_empty() {
                    "Reopen it, resuming its Claude, with a sealed try"
                } else if shell {
                    "Reopen it, with a shell"
                } else {
                    "Reopen it, resuming its Claude"
                },
                Do::Reopen(key.to_string()),
            ));
            if let Some(note) = r["note"].as_str().filter(|n| !n.is_empty()) {
                out.push(choice(
                    'n',
                    "Open its note",
                    Do::OpenTabNote(note.to_string()),
                ));
            }
            copy_dir(&mut out);
            out.push(choice('x', "Forget it…", Do::RemoveClosed(key.to_string())));
        }
    }
    out
}

/// What a count with no upstream watches: the repository's config file.
const CONFIG: &str = "config";

/// Where what a count watches for a push is now: when the repository's
/// config file last changed, which a push setting an upstream or a changed
/// upstream writes, and the commit its upstream's ref is at, read from
/// git's files (none for `CONFIG`, no upstream).
pub(crate) fn watched_at(tree: &Path, watched: &str) -> String {
    let config = crate::tabs::git::locate(tree)
        .and_then(|p| std::fs::metadata(p.common_dir.join("config")).ok())
        .and_then(|m| m.modified().ok())
        .map(|t| format!("{t:?}"))
        .unwrap_or_default();
    let at = match watched {
        "" | CONFIG => String::new(),
        r => crate::tabs::git::ref_at(tree, r).unwrap_or_default(),
    };
    format!("{config} {at}")
}

/// A worktree's branch counted at `head`: commits ahead of the default
/// branch (on origin when it is there) and not on its upstream, with git;
/// what git can't count is `None`, kept as the answer for that commit.
fn count_branch(tree: &Path, head: String) -> views::Counts {
    let counted = count_with_git(tree);
    let upstream = counted.as_ref().map(|c| c.3.clone()).unwrap_or_default();
    views::Counts {
        head,
        default: counted.as_ref().map(|c| c.0.clone()).unwrap_or_default(),
        ahead: counted.as_ref().map(|c| c.1),
        to_push: counted.as_ref().and_then(|c| c.2),
        upstream_at: watched_at(tree, &upstream),
        upstream,
    }
}

/// The default branch, the commits ahead of it, those not on the upstream
/// (`None` with none), and what to watch for a push: the upstream's ref as
/// git names it, however the config says it, else the repository's config
/// (`CONFIG`), which a push setting one writes.
fn count_with_git(tree: &Path) -> Option<(String, u32, Option<u32>, String)> {
    let git = |args: &[&str]| crate::worktree::git(tree, args).ok();
    let place = crate::tabs::git::locate(tree)?;
    let default = crate::tabs::git::default_branch(&place.common_dir)?;
    let against = [format!("origin/{default}"), default.clone()]
        .into_iter()
        .find(|r| git(&["rev-parse", "--verify", "--quiet", r]).is_some())?;
    let right = |range: &str| -> Option<u32> {
        let out = git(&["rev-list", "--left-right", "--count", range])?;
        out.split_whitespace().nth(1)?.parse().ok()
    };
    let ahead = right(&format!("{against}...HEAD"))?;
    // With no upstream, the repository's config alone is watched, which the
    // push that sets one writes, whatever remote it goes to.
    let upstream =
        git(&["rev-parse", "--symbolic-full-name", "@{upstream}"]).unwrap_or_else(|| CONFIG.into());
    Some((default, ahead, right("@{upstream}...HEAD"), upstream))
}

/// Under this many columns the chosen row's pane is behind `i`.
pub const PANE_AT: usize = 140;
/// Under these many columns the parts that matter least go, in this
/// order: the facts beside the picture, the directory, and the outcome
/// chip's words past its mark.
const FACTS_AT: usize = 160;
const DIR_AT: usize = 150;
const WORDS_AT: usize = 140;
/// The name and the directory are cut past these.
const NAME_CAP: usize = 32;
const DIR_CAP: usize = 48;
/// The picture and the facts beside it share the pane by these weights,
/// the facts' column fixed at its width.
const PICTURE_WEIGHT: usize = 58;
const FACTS_W: usize = 38;
/// The picture's rows, and the least the list keeps above the pane.
const PICTURE_ROWS: usize = 8;
const LIST_LEAST: usize = 6;

/// Whether the board draws the view: UX 2.0's, read, with rows.
pub fn shown(view: &View) -> bool {
    view.id == ID && view.loaded && view.data.setup.is_none() && !view.data.items.is_empty()
}

fn s<'a>(r: &'a Value, key: &str) -> &'a str {
    r[key].as_str().unwrap_or("")
}

/// A kind's chip's tone.
fn kind_tone(kind: &str) -> Tone {
    if kind == reopen::SESSION {
        Tone::Landing
    } else {
        Tone::Accent
    }
}

/// What became of the work: its mark and tone.
fn outcome_look(outcome: &str) -> (&'static str, Tone) {
    if outcome.starts_with("landed") {
        ("✓", Tone::Done)
    } else if outcome.starts_with("untrusted") {
        ("●", Tone::Needs)
    } else {
        ("✕", Tone::Failed)
    }
}

/// A time as the pane says it: its hour today, else its day and hour.
fn clock(ms: i64, m: &Mission) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(ms) else {
        return String::new();
    };
    let at = at.to_zoned(m.snap.tz.clone());
    let now = jiff::Timestamp::from_second(m.snap.now_secs)
        .unwrap_or_default()
        .to_zoned(m.snap.tz.clone());
    if at.date() == now.date() {
        at.strftime(crate::ui::when::CLOCK).to_string()
    } else {
        format!(
            "{} {}",
            at.strftime("%b %-d"),
            at.strftime(crate::ui::when::CLOCK)
        )
    }
}

/// The directory cut from its start, so its end shows.
fn dir_cut(dir: &str, w: usize) -> String {
    if width(dir) <= w || w == 0 {
        return dir.to_string();
    }
    let chars: Vec<char> = dir.chars().collect();
    let mut kept = String::new();
    for c in chars.iter().rev() {
        if width(&kept) + 2 > w {
            break;
        }
        kept.insert(0, *c);
    }
    format!("…{kept}")
}

/// A worktree's line (board 18's "Worktrees with no tab"): its name bold,
/// its repository dim, its PR's and its commits' chips, and when it was
/// last used at the right edge; or the merged ones' fold line.
fn worktree_line(
    item: &Item,
    r: &Value,
    cols: usize,
    chosen: bool,
    m: &Mission,
) -> Vec<Span<'static>> {
    let theme = &m.snap.theme;
    let caps = m.snap.caps;
    if s(r, "kind") == reopen::MERGED {
        let mark = if r["shown"].as_bool() == Some(true) {
            "▾"
        } else {
            "▸"
        };
        let folded = if r["shown"].as_bool() == Some(true) {
            ""
        } else {
            ", folded"
        };
        let tone = if chosen { Tone::Text } else { Tone::Dim };
        return vec![
            Span::raw("   "),
            Span::styled(format!("{mark} {}{folded}", item.title), tone.bold(theme)),
            Span::styled(
                "   Enter: show them, or remove them after asking",
                Tone::Faint.style(theme),
            ),
        ];
    }
    let chip_of = |text_key: &str, tone_key: &str| {
        let words = s(r, text_key);
        if words.is_empty() {
            Vec::new()
        } else {
            let mut chip = kit::chip(
                words,
                crate::mission::render::tone_named(s(r, tone_key)),
                caps,
                theme,
            );
            chip.push(Span::raw(" "));
            chip
        }
    };
    let mut chips = chip_of("pr", "prTone");
    chips.extend(chip_of("commits", "commitsTone"));
    let when = when::ago(
        item.time.map(|t| t.div_euclid(1000)),
        m.snap.now_secs,
        Said::Ago,
    );
    let repo = s(r, "repo");
    let at = kit::columns(
        &[
            Col::Fixed {
                min: 8,
                natural: width(&item.title),
                cap: NAME_CAP,
            },
            Col::Stretch {
                weight: 1,
                min: 0,
                max: Some(24),
            },
            Col::Fixed {
                min: 0,
                natural: kit::spans_width(&chips),
                cap: 56,
            },
            Col::Right {
                natural: width(&when),
                cap: 12,
            },
        ],
        cols.saturating_sub(4),
        1,
        &[1],
    );
    let name_style = if chosen {
        Tone::Text.bold(theme).fg(theme.bright)
    } else {
        Tone::Text.bold(theme)
    };
    let mut line = vec![Span::raw("   ")];
    let mut put = |spans: Vec<Span<'static>>, slot: Option<(usize, usize)>| {
        if let Some((x, w)) = slot {
            kit::place(&mut line, spans, (x + 3, w));
        }
    };
    put(
        vec![Span::styled(text::cut(&item.title, NAME_CAP), name_style)],
        at[0],
    );
    if let Some((_, w)) = at[1] {
        put(
            vec![Span::styled(text::cut(repo, w), Tone::Dim.style(theme))],
            at[1],
        );
    }
    put(chips, at[2]);
    put(vec![Span::styled(when, Tone::Faint.style(theme))], at[3]);
    line
}

/// Whether a row is one line (a worktree's, the fold line) rather than two.
fn one_line(item: &Item) -> bool {
    matches!(reopen::kind_of(item), reopen::WORKTREE | reopen::MERGED)
}

/// A worktree's pane: its name, where it is, its branch counted and the
/// last prompt given there; or the merged ones', each named.
fn worktree_pane(item: &Item, r: &Value, cols: usize, m: &Mission) -> Vec<Vec<Span<'static>>> {
    let theme = &m.snap.theme;
    let inner = cols.saturating_sub(4);
    if s(r, "kind") == reopen::MERGED {
        let mut out = kit::pane(
            &item.title,
            vec![Span::styled(item.detail.clone(), Tone::Dim.style(theme))],
            inner,
            theme,
        );
        for t in r["trees"].as_array().into_iter().flatten() {
            let t = crate::paths::tilde(t.as_str().unwrap_or(""));
            out.push(vec![Span::styled(
                dir_cut(&t, inner),
                Tone::Text.style(theme),
            )]);
        }
        return out;
    }
    let when = when::ago(
        item.time.map(|t| t.div_euclid(1000)),
        m.snap.now_secs,
        Said::Ago,
    );
    let mut facts = vec![s(r, "dir").to_string(), "no tab".to_string()];
    if !when.is_empty() {
        facts.push(format!("last used {when}"));
    }
    let mut out = kit::pane(
        &item.title,
        vec![Span::styled(facts.join(" · "), Tone::Dim.style(theme))],
        inner,
        theme,
    );
    let branch = s(r, "branch");
    if !branch.is_empty() {
        let mut said = Vec::new();
        if let Some(n) = r["ahead"].as_u64() {
            let default = Some(s(r, "default"))
                .filter(|d| !d.is_empty())
                .unwrap_or("main");
            said.push(format!(
                "{n} commit{} ahead of {default}",
                if n == 1 { "" } else { "s" }
            ));
        }
        if !s(r, "commits").is_empty() && !s(r, "commits").ends_with("ahead") {
            said.push(s(r, "commits").to_string());
        }
        let mut line = vec![
            Span::styled("Branch ", Tone::Dim.style(theme)),
            Span::styled(branch.to_string(), Tone::Text.style(theme)),
        ];
        if !said.is_empty() {
            line.push(Span::styled(
                format!(" · {}", said.join(" · ")),
                Tone::Dim.style(theme),
            ));
        }
        out.push(line);
    }
    let prompt = s(r, "prompt");
    if !prompt.is_empty() {
        out.push(vec![
            Span::styled("> ", Tone::Faint.style(theme)),
            Span::styled(prompt.replace('\n', " "), Tone::Dim.style(theme)),
        ]);
    }
    out
}

/// A row's two lines: its chips, name, directory and when; then its prompt.
fn row_lines(
    item: &Item,
    r: &Value,
    cols: usize,
    chosen: bool,
    m: &Mission,
) -> [Vec<Span<'static>>; 2] {
    let theme = &m.snap.theme;
    let caps = m.snap.caps;
    let kind = s(r, "kind");
    let outcome = s(r, "outcome");
    let (mark, tone) = outcome_look(outcome);
    let outcome_text = if outcome.is_empty() {
        String::new()
    } else if cols >= WORDS_AT {
        format!("{mark} {outcome}")
    } else {
        mark.to_string()
    };
    let kind_chip = kit::chip(kind, kind_tone(kind), caps, theme);
    let outcome_chip = if outcome_text.is_empty() {
        Vec::new()
    } else {
        kit::chip(&outcome_text, tone, caps, theme)
    };
    let when = when::ago(
        item.time.map(|t| t.div_euclid(1000)),
        m.snap.now_secs,
        Said::Ago,
    );
    let dir = s(r, "dir");
    let at = kit::columns(
        &[
            Col::Fixed {
                min: 0,
                natural: width("session") + 3,
                cap: 12,
            },
            Col::Fixed {
                min: 8,
                natural: width(&item.title),
                cap: NAME_CAP,
            },
            Col::Stretch {
                weight: 1,
                min: 0,
                max: Some(DIR_CAP),
            },
            Col::Fixed {
                min: 0,
                natural: kit::spans_width(&outcome_chip),
                cap: 40,
            },
            Col::Right {
                natural: width(&when),
                cap: 10,
            },
        ],
        cols.saturating_sub(2),
        1,
        &[2],
    );
    let dir_shown = cols >= DIR_AT;
    let name_style = if chosen {
        Tone::Text.bold(theme).fg(theme.bright)
    } else {
        Tone::Text.bold(theme)
    };
    let mut first = vec![Span::raw(" ")];
    let mut put = |spans: Vec<Span<'static>>, slot: Option<(usize, usize)>| {
        if let Some((x, w)) = slot {
            kit::place(&mut first, spans, (x + 1, w));
        }
    };
    put(kind_chip, at[0]);
    put(
        vec![Span::styled(text::cut(&item.title, NAME_CAP), name_style)],
        at[1],
    );
    if dir_shown && let Some((_, w)) = at[2] {
        put(
            vec![Span::styled(dir_cut(dir, w), Tone::Dim.style(theme))],
            at[2],
        );
    }
    put(outcome_chip, at[3]);
    put(vec![Span::styled(when, Tone::Faint.style(theme))], at[4]);
    let prompt = s(r, "prompt");
    let second = if prompt.is_empty() {
        vec![Span::styled("   no prompt", Tone::Faint.style(theme))]
    } else {
        vec![Span::styled(
            format!("   > {}", prompt.replace('\n', " ")),
            Tone::Dim.style(theme),
        )]
    };
    [first, second]
}

/// The chosen row's pane's lines, and where in them its picture goes (its
/// first line, x and width), `cols` wide.
type PaneOut = (Vec<Vec<Span<'static>>>, Option<(usize, usize, usize)>);

fn pane_lines(item: &Item, r: &Value, cols: usize, m: &Mission) -> PaneOut {
    if one_line(item) {
        return (worktree_pane(item, r, cols, m), None);
    }
    let theme = &m.snap.theme;
    let inner = cols.saturating_sub(4);
    let kind = s(r, "kind");
    let mut facts: Vec<String> = Vec::new();
    let closed = r["closed"].as_i64().unwrap_or(0);
    let when = when::ago(Some(closed.div_euclid(1000)), m.snap.now_secs, Said::Ago);
    facts.push(if kind == reopen::SESSION {
        format!("last used {when}")
    } else {
        format!("closed {when}")
    });
    if let Some(n) = r["panes"].as_u64().filter(|n| *n > 0) {
        facts.push(format!("{n} pane{}", if n == 1 { "" } else { "s" }));
    }
    if let Some(id) = r["session"].as_str() {
        let short: String = id.chars().take(4).collect();
        facts.push(format!("Claude session {short}…"));
    }
    let mut out = kit::pane(
        &item.title,
        vec![Span::styled(facts.join(" · "), Tone::Dim.style(theme))],
        inner,
        theme,
    );
    let words = format!("Reopening brings back {}.", reopen::brings_back(r));
    for w in text::wrap(&words, inner.min(kit::WRAP_MAX)) {
        out.push(vec![Span::styled(w, Tone::Text.style(theme))]);
    }
    let mut times = Vec::new();
    if let Some(opened) = r["opened"].as_i64().filter(|o| *o > 0) {
        times.push(format!("Opened {}", clock(opened, m)));
    }
    if closed > 0 {
        let word = if kind == reopen::SESSION {
            "last used"
        } else {
            "closed"
        };
        let word = if times.is_empty() {
            let mut w = word.to_string();
            w[..1].make_ascii_uppercase();
            w
        } else {
            word.to_string()
        };
        times.push(format!("{word} {}", clock(closed, m)));
    }
    if let Some(n) = r["turns"].as_u64() {
        times.push(format!("{n} turn{}", if n == 1 { "" } else { "s" }));
    }
    let parts = times;
    let times = parts.join(" · ");
    let has_screen = m.snap.reopen_shot.is_some() && r["screen"].is_string();
    if !has_screen {
        if !times.is_empty() {
            out.push(vec![Span::styled(times, Tone::Dim.style(theme))]);
        }
        return (out, None);
    }
    out.push(kit::label("Last screen", Tone::Dim, None, inner, theme));
    let at = kit::columns(
        &[
            Col::Stretch {
                weight: PICTURE_WEIGHT,
                min: 20,
                max: None,
            },
            Col::Fixed {
                min: 0,
                natural: FACTS_W,
                cap: FACTS_W,
            },
        ],
        inner,
        2,
        &[1],
    );
    let picture_at = out.len();
    let facts_beside = cols >= FACTS_AT && at[1].is_some();
    // A line a fact or a few, none split, so "Opened Nov 9 3:05 PM" or
    // "41 turns" reads whole.
    let facts_lines: Vec<String> = if facts_beside {
        let mut lines: Vec<String> = Vec::new();
        for part in &parts {
            match lines.last_mut() {
                Some(last) if width(last) + 3 + width(part) <= FACTS_W => {
                    last.push_str(" · ");
                    last.push_str(part);
                }
                _ => lines.extend(text::wrap(part, FACTS_W)),
            }
        }
        lines
    } else {
        Vec::new()
    };
    let (px, pw) = at[0].unwrap_or((0, inner));
    for row in 0..PICTURE_ROWS {
        let mut line = vec![Span::raw(" ".repeat(px + pw))];
        if let (Some((fx, fw)), Some(f)) = (at[1], facts_lines.get(row)) {
            kit::place(
                &mut line,
                vec![Span::styled(f.clone(), Tone::Dim.style(theme))],
                (fx, fw),
            );
        }
        out.push(line);
    }
    if !facts_beside && !times.is_empty() {
        out.push(vec![Span::styled(times, Tone::Dim.style(theme))]);
    }
    (out, Some((picture_at, px, pw)))
}

/// The board, under the view's bar.
pub fn board(
    view: &View,
    cols: usize,
    rows: usize,
    m: &Mission,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
    images: &mut Vec<Image>,
) {
    let theme = &m.snap.theme;
    let items = &view.data.items;
    let cursor = (m.cursor.max(0) as usize).min(items.len().saturating_sub(1));
    let chosen = items.get(cursor).filter(|i| !views::is_header(i));
    let body = rows.saturating_sub(1 + lines.len());
    let wide = cols >= PANE_AT;
    let pane = chosen
        .and_then(|i| Some((i, reopen::of(i)?)))
        .map(|(i, r)| pane_lines(i, r, cols, m));
    // Under PANE_AT, `i` shows the pane in the list's place, while a row
    // is chosen (a view beside it with the focus chooses none here).
    if !wide
        && m.alone.contains(&crate::usage::reopen_view::ID)
        && let Some((pane, picture)) = pane
    {
        hits.push(HitBox::in_place(lines.len()));
        put_pane(pane, picture, cols, body, m, lines, hits, images);
        return;
    }
    let pane = pane.filter(|(p, _)| wide && body >= p.len() + 1 + LIST_LEAST);
    let pane_h = pane.as_ref().map_or(0, |(p, _)| p.len() + 1);
    let room = body.saturating_sub(pane_h).max(1);
    // Each row is two lines, a heading one; the window on them keeps the
    // chosen row in sight.
    let heights: Vec<usize> = items
        .iter()
        .map(|i| {
            if views::is_header(i) || one_line(i) {
                1
            } else {
                2
            }
        })
        .collect();
    let mut first = 0;
    while first < cursor && heights[first..=cursor].iter().sum::<usize>() > room {
        first += 1;
    }
    // C-d and C-u page by where each row was laid out.
    let y = lines.len();
    crate::mission::page::mark_heights(hits, y, room, &heights, first);
    let full = cols;
    let mut used = 0;
    for (index, item) in items.iter().enumerate().skip(first) {
        let h = heights[index];
        if used + h > room {
            break;
        }
        used += h;
        let is_chosen = index == cursor && m.cursor >= 0;
        let hovered = !is_chosen && m.hover == Some(Spot::Index(index as isize));
        let spot = Spot::Index(index as isize);
        if views::is_header(item) {
            let count = item.data["count"].as_u64().map(|n| n as usize);
            hits.push(HitBox {
                y: lines.len() as u16,
                x0: 0,
                x1: full.saturating_sub(1) as u16,
                spot,
            });
            lines.push(Line {
                spans: kit::label(&item.title, Tone::Dim, count, full, theme),
                fill: None,
            });
            continue;
        }
        let Some(r) = reopen::of(item) else {
            continue;
        };
        let drawn: Vec<Vec<Span<'static>>> = if one_line(item) {
            vec![worktree_line(item, r, full, is_chosen, m)]
        } else {
            row_lines(item, r, full, is_chosen, m).into()
        };
        for spans in drawn {
            hits.push(HitBox {
                y: lines.len() as u16,
                x0: 0,
                x1: full.saturating_sub(1) as u16,
                spot,
            });
            lines.push(Line {
                spans: kit::row(spans, full, is_chosen, theme),
                fill: hovered.then_some(theme.panel),
            });
        }
    }
    if let Some((pane, picture)) = pane {
        let top = lines.len();
        while lines.len() < top + room.saturating_sub(used) {
            lines.push(Line {
                spans: vec![Span::raw(" ".repeat(full))],
                fill: None,
            });
        }
        lines.push(Line {
            spans: vec![kit::rule(full, theme)],
            fill: None,
        });
        put_pane(pane, picture, cols, pane_h - 1, m, lines, hits, images);
    }
}

/// The pane's lines put under what is there, from where J, K, C-d and
/// C-u scrolled it (`Mission::side_top`), indented two columns, its
/// picture placed as an image over its blank lines while they all show.
#[allow(clippy::too_many_arguments)]
fn put_pane(
    pane: Vec<Vec<Span<'static>>>,
    picture: Option<(usize, usize, usize)>,
    cols: usize,
    room: usize,
    m: &Mission,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
    images: &mut Vec<Image>,
) {
    let top = lines.len();
    let last = pane.len().saturating_sub(room);
    let first = m.side_top().min(last);
    for l in pane.into_iter().skip(first).take(room) {
        hits.push(HitBox {
            y: lines.len() as u16,
            x0: 0,
            x1: cols.saturating_sub(1) as u16,
            spot: Spot::Side(last),
        });
        let mut spans = vec![Span::raw("  ")];
        spans.extend(l);
        lines.push(Line {
            spans: kit::fit(spans, cols, Style::new()),
            fill: None,
        });
    }
    if let (Some((at, x, w)), Some(shot)) = (picture, m.snap.reopen_shot.as_ref())
        && let Some(at) = at.checked_sub(first)
        && at + PICTURE_ROWS <= room
    {
        images.push(Image {
            name: "mission/reopen/screen".into(),
            x: (x + 2) as u16,
            y: (top + at) as u16,
            width: w as u16,
            height: PICTURE_ROWS as u16,
            shape: Shape::Screen {
                shot: Arc::clone(shot),
            },
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_directory_keeps_its_end() {
        assert_eq!(dir_cut("~/code/app", 20), "~/code/app");
        let cut = dir_cut("~/code/some/very/long/path/to/worktree", 16);
        assert!(cut.starts_with('…') && cut.ends_with("worktree"));
        assert!(width(&cut) <= 16);
    }

    #[test]
    fn each_outcome_has_its_mark_and_tone() {
        assert_eq!(outcome_look("landed a3f1"), ("✓", Tone::Done));
        assert_eq!(outcome_look("tests failed"), ("✕", Tone::Failed));
        assert_eq!(outcome_look("changes asked"), ("✕", Tone::Failed));
        assert_eq!(
            outcome_look("untrusted · resumes sealed"),
            ("●", Tone::Needs)
        );
    }
}
