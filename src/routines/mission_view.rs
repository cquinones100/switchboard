//! The Routines view as mission control asks for it (`MissionView`):
//! the routines the part holds, drawn by `view::board`, each one's menu
//! (board 76), the view's own "New routine…", and what they do on the
//! routines part.

use serde_json::Value;

use super::Routines;
use super::view;
use crate::items::{Item, ViewData};
use crate::mission::Mission;
use crate::mission::choices::{Choice, Ctx, Do};
use crate::mission::mission_view::{Asking, Canvas, MissionView};
use crate::mission::views::{self, Group, View, ViewId};
use crate::mux::input::{Key, KeyCode};
use crate::mux::server::{ClientId, Server};
use crate::settings;
use crate::ui::kit::Tone;

/// What an option of a routine's menu does, by its name.
const RUN_NOW: &str = "run-now";
/// Its session opened in a tab, `claude --resume`.
const OPEN_SESSION: &str = "open-session";
/// The tools its last run needed added to its own, and run again.
const ALLOW_NEEDED: &str = "allow-needed";
const EDIT: &str = "edit";
const PAUSE: &str = "pause";
const RESUME: &str = "resume";
/// Toggles: paused or not, by the key.
const PAUSE_OR_RESUME: &str = "pause-or-resume";
const DELETE: &str = "delete";
/// The view's own "New routine…".
const NEW: &str = "new";

/// Your prompts run on a schedule.
pub const ID: ViewId = ViewId::new("routines");

pub struct RoutinesView;

impl MissionView for RoutinesView {
    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Routines"
    }

    fn about(&self) -> &'static str {
        "your prompts run on a schedule, their runs this week"
    }

    fn detail(&self) -> &'static str {
        "Each routine with when it runs next, where it runs and how its last run went, then this week's runs by day; beside, the chosen one's prompt, today's runs and its next ones. n makes one, r runs it now, e changes it, p pauses it. Settings' \"Routines\" (routines)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "routines", "schedule"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Work, 3)
    }

    fn data(&self, s: &mut Server, _asking: &Asking<'_>) -> Option<ViewData> {
        settings::is_on(settings::Key::ROUTINES).then(|| ViewData {
            items: s.part::<Routines>().items(),
            empty: Some(view::EMPTY.into()),
            at: Some(1),
            ..ViewData::default()
        })
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        let items = view.data.items.iter().filter(|i| !views::is_header(i));
        (items.count(), Tone::Dim)
    }

    /// How many, and when the next runs.
    fn header_words(&self, view: &View, m: &Mission) -> Option<String> {
        let now = jiff::Timestamp::from_second(m.snap.now_secs)
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
            .to_zoned(m.snap.tz.clone());
        Some(view::bar_words(view, &now))
    }

    fn notices(&self) -> Option<&'static str> {
        Some("routines")
    }

    /// Recurring, Once and Ran once.
    fn side_by_side(&self, _v: &View, _m: &Mission) -> bool {
        true
    }

    fn follows_chosen(&self, _m: &Mission) -> bool {
        true
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        view::board(v, m, c.cols, c.rows, c.lines, c.hits);
    }

    fn alone_label(
        &self,
        _m: &Mission,
        cols: usize,
        chosen: Option<&Item>,
    ) -> Option<&'static str> {
        (cols < view::BESIDE_AT && chosen.is_some()).then_some("Show the chosen routine")
    }

    /// Allowing what its last run needed and running it again, first while
    /// there is something; its last session opened in a tab, once it has
    /// one; run it now, edit, pause or resume, delete.
    fn item_choices(&self, item: &Item, _ctx: &Ctx<'_>) -> Vec<Choice> {
        let Some(id) = view::id_of(item).map(str::to_string) else {
            return Vec::new();
        };
        // No letter keys (board 76): moved with ↑↓ or /, chosen with Enter
        // or a click.
        let plain = |label: &str, act: &'static str| Choice {
            key: ' ',
            label: label.into(),
            act: Do::View {
                view: ID,
                item: id.clone(),
                act,
            },
        };
        let needs: Vec<&str> = item
            .data
            .get("needs")
            .and_then(Value::as_array)
            .map(|n| n.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut out = Vec::new();
        if !needs.is_empty() {
            // A whole tool is said as one ("all of Bash"), never as a rule.
            let allowing: Vec<String> =
                needs.iter().map(|n| super::headless::allowing(n)).collect();
            // Asks first, with each rule whole.
            let label = format!("Allow {} and run it again…", allowing.join(", "));
            out.push(plain(&label, ALLOW_NEEDED));
        }
        if item.data.get("session").and_then(Value::as_bool) == Some(true) {
            out.push(plain("Open its last session in a tab", OPEN_SESSION));
        }
        out.push(plain("Run it now", RUN_NOW));
        out.push(plain("Edit it", EDIT));
        let paused = item.data.get("paused").and_then(Value::as_bool) == Some(true);
        out.push(if paused {
            plain("Resume it", RESUME)
        } else {
            plain("Pause it", PAUSE)
        });
        // Asks first; Claude Code keeps its sessions.
        out.push(plain("Delete it…", DELETE));
        out
    }

    /// A failed routine's why.
    fn notice_whole(&self) -> bool {
        true
    }

    fn said(&self, act: &str) -> Option<&'static str> {
        match act {
            RUN_NOW => Some("you ran it again"),
            OPEN_SESSION => Some("you opened its session"),
            ALLOW_NEEDED => Some("you allowed what it needed and ran it again"),
            _ => None,
        }
    }

    fn act(&self, s: &mut Server, client: ClientId, id: &str, act: &str) -> Option<String> {
        s.with(|p: &mut Routines, ctx| match act {
            RUN_NOW => p.run_now(ctx, client, id),
            OPEN_SESSION => {
                p.open_session(ctx, client, id);
                None
            }
            ALLOW_NEEDED => p.allow_needed(ctx, client, id),
            EDIT => {
                p.edit(ctx, client, id);
                None
            }
            PAUSE => p.pause(ctx, id, Some(true)),
            RESUME => p.pause(ctx, id, Some(false)),
            PAUSE_OR_RESUME => p.pause(ctx, id, None),
            DELETE => {
                p.delete(ctx, client, id);
                None
            }
            _ => None,
        })
    }

    fn view_acts(&self, _s: &Server, _m: &Mission) -> Vec<(String, &'static str)> {
        vec![("New routine…".into(), NEW)]
    }

    fn acts_in_the_app(&self, _act: &str) -> bool {
        true
    }

    fn view_act(&self, s: &mut Server, client: ClientId, act: &str) {
        if act == NEW {
            s.with(|p: &mut Routines, ctx| p.new_routine(ctx, client));
        }
    }

    /// n a new routine; on the chosen one, r runs it now, e changes it, p
    /// pauses or resumes it, o opens its last session in a tab, x deletes
    /// it after asking.
    fn key(&self, s: &mut Server, client: ClientId, m: &mut Mission, k: Key) -> bool {
        let Some(v) = m.current().cloned() else {
            return false;
        };
        if !k.mods.is_empty() {
            return false;
        }
        if k.code == KeyCode::Char('n') {
            self.view_act(s, client, NEW);
            return true;
        }
        let chosen = view::chosen(m, &v);
        let Some(id) = chosen.and_then(|i| view::id_of(&v.data.items[i])) else {
            return false;
        };
        if let Some(i) = chosen {
            m.cursor = i as isize;
        }
        let act = match k.code {
            KeyCode::Char('r') => RUN_NOW,
            KeyCode::Char('e') => EDIT,
            KeyCode::Char('p') => PAUSE_OR_RESUME,
            KeyCode::Char('o') => OPEN_SESSION,
            KeyCode::Char('x') => DELETE,
            _ => return false,
        };
        if let Some(note) = self.act(s, client, id, act) {
            m.note = Some(note);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::Spot;
    use crate::mission::render::drawn;
    use crate::mission::render::tests::{list_view, mission, tab, texts};
    use crate::sidebar::model::tests::rules;

    #[test]
    fn it_draws_its_rows_week_and_pane_at_any_width() {
        use crate::routines::routine::{Outcome, Routine, Run};
        use crate::routines::schedule::{Days, Schedule};
        use std::collections::HashMap;
        let now_secs = rules().now_secs();
        let now = jiff::Timestamp::from_second(now_secs)
            .unwrap()
            .to_zoned(jiff::tz::TimeZone::UTC);
        let routine = |id: &str, name: &str, schedule| Routine {
            id: id.into(),
            name: name.into(),
            dir: "/work/api".into(),
            when: String::new(),
            schedule,
            when_missed: crate::routines::WhenMissed::OnWaking,
            prompt: "Read the new issues and sort them by area.".into(),
            model: String::new(),
            tools: vec!["Read".into(), "Glob".into(), "Grep".into()],
            needs: Vec::new(),
            paused: false,
            session: "s1".into(),
            session_dir: "/work/api".into(),
            output: String::new(),
            handled: now_secs - 60,
        };
        let triage = routine(
            "r1",
            "Morning triage",
            Schedule::Days {
                days: Days::ALL,
                at: 8 * 60 + 45,
            },
        );
        let once = routine(
            "r2",
            "Ship notes",
            Schedule::Once {
                at: now_secs + 7200,
            },
        );
        let runs = HashMap::from([(
            "r1".to_string(),
            vec![
                Run {
                    due: now_secs - 600,
                    ran: now_secs - 600,
                    tab: "9".into(),
                    secs: 95,
                    cost: 0.12,
                    outcome: Outcome::Ran,
                    words: "Sorted four new issues".into(),
                },
                Run {
                    due: now_secs - 300,
                    ran: 0,
                    tab: String::new(),
                    secs: 0,
                    cost: 0.0,
                    outcome: Outcome::Missed,
                    words: "asleep past 8:45 AM, so skipped".into(),
                },
            ],
        )]);
        let live = HashMap::new();
        let facts = view::Facts {
            now,
            live: &live,
            runs: &runs,
        };
        let items = view::items(&[triage, once], &facts);
        let view = list_view(ID, "Routines", items);
        let mut nine = tab(9, "Morning triage");
        nine.index = 9;
        let draw = |cols: usize, pane: bool| {
            let mut m = mission(vec![nine.clone()], vec![view.clone()]);
            m.snap.all_tabs = vec![nine.clone()];
            m.view = 1;
            m.size = (cols as u16, 44);
            if pane {
                m.alone.insert(ID);
            }
            let (lines, hits, _, _) = drawn(&m, cols, 44);
            (texts(&lines).join("\n"), hits)
        };
        let (text, hits) = draw(240, false);
        for want in [
            "RECURRING",
            "ONCE",
            "Morning triage",
            "Every day at 8:45 AM",
            "Read, Glob, Grep",
            "THIS WEEK",
            "PROMPT",
            "added to Claude's system prompt",
            "run now, edit, pause or delete it",
            "ALLOWED TOOLS",
            "another tool fails the run, naming it",
            "HOW IT RUNS",
            "A headless Claude in its directory, opening no tab.",
            "RUNS TODAY",
            "Sorted four new issues",
            "1m  $0.12",
            "2 routines · next at",
            "– missed or still running, so skipped",
        ] {
            assert!(text.contains(want), "{want}: {text}");
        }
        assert!(
            text.lines()
                .any(|l| l.contains("AM  │") || l.contains("PM  │")),
            "when it runs next at the list's right edge: {text}"
        );
        assert!(hits.iter().any(|h| matches!(h.spot, Spot::Index(0))));
        assert!(hits.iter().any(|h| matches!(h.spot, Spot::Key(_))));

        assert!(
            hits.iter().any(|h| matches!(h.spot, Spot::Side(_))),
            "the pane scrolls"
        );

        // Many routines: the chosen one's rows stay in sight.
        let many: Vec<Routine> = (0..20)
            .map(|i| {
                routine(
                    &format!("m{i:02}"),
                    &format!("Routine {i:02}"),
                    Schedule::Days {
                        days: Days::ALL,
                        at: 9 * 60 + i,
                    },
                )
            })
            .collect();
        let items = view::items(&many, &facts);
        let mut m = mission(Vec::new(), vec![list_view(ID, "Routines", items)]);
        m.view = 1;
        m.size = (240, 30);
        m.cursor = 19;
        let (lines, _, _, _) = drawn(&m, 240, 30);
        let text = texts(&lines).join("\n");
        assert!(text.contains("▌↻  Routine 19"), "{text}");
        assert!(
            text.contains("THIS WEEK"),
            "the last chosen shows the week: {text}"
        );

        assert!(!text.contains("tab 9"), "no run names a tab: {text}");

        // Under 160: the rows' schedule goes.
        let (text, _) = draw(150, false);
        assert!(text.contains("1m  $0.12"), "{text}");
        assert!(!text.contains("Every day at 8:45 AM  "), "{text}");
        assert!(text.contains("PROMPT"), "{text}");

        // Under 140 the pane is behind i.
        let (text, _) = draw(120, false);
        assert!(!text.contains("PROMPT"), "{text}");
        assert!(
            !text.contains("i the chosen routine"),
            "no letter keys: {text}"
        );
        let (text, _) = draw(120, true);
        assert!(
            text.contains("PROMPT") && text.contains("run now, edit, pause or delete it"),
            "{text}"
        );
        assert!(!text.contains("THIS WEEK"), "{text}");

        // A run that reached for a tool off its list: failed, naming it, in
        // the row's chip, the pane's runs and Enter's keycap (board 29).
        let mut needing = routine(
            "r1",
            "Morning triage",
            Schedule::Days {
                days: Days::ALL,
                at: 8 * 60 + 45,
            },
        );
        needing.needs = vec!["Bash".into()];
        // A long list of tools, as the starters have, leaves room for it.
        needing.tools = (0..10)
            .map(|i| format!("mcp__claude_ai_Slack__slack_tool_{i}"))
            .collect();
        let failed = HashMap::from([(
            "r1".to_string(),
            vec![Run {
                due: now_secs - 600,
                ran: now_secs - 600,
                tab: String::new(),
                secs: 22,
                cost: 0.02,
                outcome: Outcome::Failed,
                words: "needs Bash".into(),
            }],
        )]);
        let facts = view::Facts {
            now: facts.now.clone(),
            live: &live,
            runs: &failed,
        };
        let items = view::items(&[needing], &facts);
        let view = list_view(ID, "Routines", items);
        let mut m = mission(vec![nine.clone()], vec![view]);
        m.view = 1;
        m.size = (240, 44);
        let (lines, _, _, _) = drawn(&m, 240, 44);
        let text = texts(&lines).join("\n");
        assert!(
            text.contains("· failed: needs Bash"),
            "the row's chip: {text}"
        );
        assert!(
            text.contains("✕ failed: needs Bash"),
            "the pane's run: {text}"
        );
        assert!(
            text.contains("actions: allow Bash and run it again first"),
            "{text}"
        );
    }
}
