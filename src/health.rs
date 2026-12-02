//! The health light (UX 2.0 boards 201 to 203): nothing while all is well,
//! and a red `●` on the sidebar's top line (with the sidebar hidden, at the
//! right end of the tab header) naming what quietly stopped, so it is seen
//! before what it stopped is missed; a click on it, its Tab stop or M-p's
//! "What stopped" opens a box listing each problem and where to look.
//!
//! What it watches, each from the record its own part keeps:
//!
//! - saves: a layout write that failed, or went unanswered for
//!   `persist::stopped_after`, as `saves Nm old`, `N` from the last write
//!   that landed (src/mux/persist.rs).
//! - lookups: one still waiting on its answer after
//!   `schedule::stuck_after`, which is never asked again until it answers,
//!   as `<label> not updating`, by the view it feeds (src/sources/schedule.rs).
//! - connectors: a Claude connector recorded as not connected in the last
//!   `CONNECTOR_FOR_MS`, as `<service> not connected` (`connectors.json`,
//!   src/connector.rs).
//! - GitHub: under `schedule::LOW` of its hour's limit left, as
//!   `GitHub: N% of the hour left`, until it resets.
//!
//! It is a part of the server (`Health`), checked on its tick, which reads
//! `connectors.json` (a file of a few lines) and GitHub's last limit and
//! asks the core for the saves and the lookups (`Ctx::save_stopped`,
//! `Ctx::sources`), keeping the problems the sidebar and the header draw
//! from, so nothing on the drawing path reads a file or waits. With Settings' `health_light` off it
//! checks nothing and nothing is shown; the parts keep their own records
//! either way.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use crate::mux::PaneId;
use crate::mux::input::{Key, KeyCode};
use crate::mux::part::{Ctx, CtxExt, Part};
use crate::mux::server::{ClientId, Server};
use crate::settings::{self, Key as SettingKey};
use crate::sidebar::Owner;
use crate::sources::schedule;
use crate::ui::menu::{Menu, MenuOption};
use crate::ui::when;
use crate::{connector, integrations::github, paths, util};
use switchboard_plugin_api::Manifest;

/// The kind of the box of what stopped, which the tick finds open by, and
/// M-p's command that opens it.
pub const BOX: &str = "health";

/// How long a connector recorded as not connected is named.
pub const CONNECTOR_FOR_MS: i64 = 2 * 60 * 60 * 1000;

/// One thing that stopped: what the mark says, and where to look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// What stopped, whatever its words say of how long: `saves`, a
    /// view's label, a service, `GitHub`.
    pub source: String,
    pub what: String,
    pub look: String,
}

impl Problem {
    fn new(source: &str, what: impl Into<String>, look: impl Into<String>) -> Problem {
        Problem {
            source: source.to_string(),
            what: what.into(),
            look: look.into(),
        }
    }
}

/// The health light, a part of the server ticked with the rest: the
/// problems as the last tick found them, empty while all is well.
#[derive(Default)]
pub struct Health {
    pub problems: Vec<Problem>,
    /// The clients whose box of what stopped was under another when what
    /// stopped changed, drawn again once it is in front.
    behind: HashSet<ClientId>,
}

impl Health {
    /// The problems joined by commas and how many, as the sidebar's mark
    /// draws them; `None` while all is well.
    pub fn mark(&self) -> Option<(String, usize)> {
        self.words().map(|w| (w, self.problems.len()))
    }

    /// The problems joined by commas, as the mark names them.
    pub fn words(&self) -> Option<String> {
        (!self.problems.is_empty()).then(|| {
            self.problems
                .iter()
                .map(|p| p.what.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
    }
}

/// Saving, stopped for `stopped` (`Persist::stopped`).
pub fn saves(stopped: Option<Duration>) -> Option<Problem> {
    let span = when::span(stopped?.as_secs() as i64);
    let log = paths::tilde(paths::state_dir().join("server.log"));
    Some(Problem::new(
        "saves",
        format!("saves {span} old"),
        format!("Saving has stopped for {span}; a write that failed says why in {log}"),
    ))
}

/// The views whose lookups are stuck, by their labels (`Schedule::stuck`).
pub fn lookups(labels: &[&str], after: Duration) -> Vec<Problem> {
    labels
        .iter()
        .map(|label| {
            Problem::new(
                label,
                format!("{label} not updating"),
                format!(
                    "Its lookup has waited over {} for an answer; the view shows what it last had",
                    when::span(after.as_secs() as i64)
                ),
            )
        })
        .collect()
}

/// The connectors `connectors.json` records as not connected within
/// `CONNECTOR_FOR_MS` of `now_ms`.
pub fn connectors(status: &Map<String, Value>, now_ms: i64) -> Vec<Problem> {
    status
        .iter()
        .filter(|(_, s)| s.get("ok").and_then(Value::as_bool) != Some(true))
        .filter(|(_, s)| {
            s.get("at")
                .and_then(Value::as_i64)
                .is_some_and(|at| now_ms - at < CONNECTOR_FOR_MS)
        })
        .map(|(service, s)| {
            let look = s
                .get("message")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
                .map_or_else(
                    || "Reconnect it with /mcp in a Claude tab".to_string(),
                    str::to_string,
                );
            Problem::new(service, format!("{service} not connected"), look)
        })
        .collect()
}

/// GitHub's hour's limit, from its tightest reading, while under
/// `schedule::LOW` is left.
pub fn github_limit(limit: Option<github::Limit>, now: &jiff::Zoned) -> Option<Problem> {
    let limit = limit?;
    let left = limit.left();
    (left < schedule::LOW).then(|| {
        Problem::new(
            "GitHub",
            format!("GitHub: {}% of the hour left", (left * 100.0).floor()),
            format!(
                "Its lookups {} until the limit resets at {}",
                if left < schedule::SCARCE {
                    "stop"
                } else {
                    "slow down"
                },
                when::clock(limit.reset.saturating_mul(1000), now)
            ),
        )
    })
}

impl Part for Health {
    fn name(&self) -> &'static str {
        "health"
    }

    fn manifest() -> Manifest {
        Manifest::new("health", "").palette(
            BOX,
            "What stopped: the health light's problems and where to look",
            "What the red ● on the sidebar's top line names: saves that failed or went unanswered, a view not updating, a Claude connector not connected and GitHub's hour's limit running low, each with where to look (Settings' health_light).",
            &["system", "health", "stopped", "saves", "connectors"],
            None,
        )
    }

    fn run(&mut self, ctx: &mut dyn Ctx, client: ClientId, _name: &str, _pane: Option<PaneId>) {
        self.open_box(ctx, client);
    }

    /// Every problem found now, kept for what draws it, every client drawn
    /// again when they change.
    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        let problems = if settings::is_on(SettingKey::HEALTH_LIGHT) {
            let now = Instant::now();
            let after = schedule::stuck_after();
            saves(ctx.save_stopped(now))
                .into_iter()
                .chain(lookups(&ctx.sources().stuck(now, after), after))
                .chain(connectors(&connector::read_status(), util::now_ms()))
                .chain(github_limit(github::tightest_limit(), &jiff::Zoned::now()))
                .collect()
        } else {
            Vec::new()
        };
        self.redraw_uncovered(ctx);
        if problems == self.problems {
            return;
        }
        // What the box lists, but for how many minutes old saving is.
        let listed = |list: &[Problem]| {
            list.iter()
                .map(|p| match p.source.as_str() {
                    "saves" => Problem::new("saves", "", ""),
                    _ => p.clone(),
                })
                .collect::<Vec<_>>()
        };
        let changed = listed(&problems) != listed(&self.problems);
        self.problems = problems;
        ctx.redraw_everywhere();
        if !changed {
            return;
        }
        // An open box follows what stopped (board 203): closed once all is
        // well, else drawn again with what stopped now while it is the box
        // in front, so one opened over it stays there. A count of minutes
        // going up alone leaves it, its cursor and its search, as it is.
        let well = self.problems.is_empty();
        let open: Vec<(ClientId, bool)> = ctx
            .clients()
            .iter()
            .filter(|(_, c)| c.overlays.layers.iter().any(|l| l.overlay.kind() == BOX))
            .map(|(id, c)| {
                let on_top = c
                    .overlays
                    .layers
                    .last()
                    .is_some_and(|l| l.overlay.kind() == BOX);
                (*id, on_top)
            })
            .collect();
        for (client, on_top) in open {
            if well || on_top {
                ctx.close_overlays(client, BOX);
            }
            if !well && on_top {
                self.open_box(ctx, client);
            }
            if !well && !on_top {
                self.behind.insert(client);
            }
        }
    }
}

impl Health {
    /// Draws again a box of what stopped that was under another when what
    /// stopped changed, once what covered it has closed; forgets one
    /// closed meanwhile.
    fn redraw_uncovered(&mut self, ctx: &mut dyn Ctx) {
        if self.behind.is_empty() {
            return;
        }
        let mut front = Vec::new();
        self.behind.retain(|id| {
            let layers = ctx.clients().get(id).map(|c| &c.overlays.layers);
            let open = layers.is_some_and(|l| l.iter().any(|l| l.overlay.kind() == BOX));
            let on_top = layers
                .and_then(|l| l.last())
                .is_some_and(|l| l.overlay.kind() == BOX);
            if on_top {
                front.push(*id);
            }
            open && !on_top
        });
        for client in front {
            ctx.close_overlays(client, BOX);
            self.open_box(ctx, client);
        }
    }

    /// The box listing each problem and where to look (board 203), from a
    /// click on the mark, its Tab stop or the palette: each problem an
    /// option, where to look on the line under it.
    pub fn open_box(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if self.problems.is_empty() {
            let words = if settings::is_on(SettingKey::HEALTH_LIGHT) {
                "Nothing has stopped."
            } else {
                "The health light is off in Settings (health_light)."
            };
            ctx.say(Some(client), words);
            return;
        }
        let options = self
            .problems
            .iter()
            .map(|p| MenuOption::new(format!("● {}", p.what)).detail(p.look.clone()))
            .collect();
        ctx.choose(
            client,
            Menu::new("Health", options).named(BOX),
            |_, _, _| {},
        );
    }
}

impl Server {
    /// The box of what stopped, from the sidebar, the header or M-p.
    pub fn health_box(&mut self, client: ClientId) {
        self.with(|h: &mut Health, ctx| h.open_box(ctx, client));
    }

    /// Whether the health light's mark is a Tab stop in a session's
    /// sidebar: while it shows on the top line (drawn there for one of the
    /// session's clients, which a narrow sidebar's chips may leave no room
    /// for, and select mode's chip takes), and not while a / search is typed, whose Tab steps through its
    /// matches. It is no row of the list, so only Tab from the last stop and
    /// Shift-Tab from the first reach it; the list's own moves never do.
    pub(crate) fn sidebar_health_stop(&self, session: &str) -> bool {
        let side = self.sidebar.sides.get(session);
        let drawn = self.sidebar.drawn.iter().any(|(id, d)| {
            d.health_at.is_some() && self.clients.get(id).is_some_and(|c| c.session == session)
        });
        !self.part::<Health>().problems.is_empty()
            && drawn
            && side.is_none_or(|s| {
                s.select.is_none() && s.filter.as_ref().is_none_or(|f| !f.is_open())
            })
    }

    /// The sidebar's cursor onto the health light's mark.
    pub(crate) fn sidebar_to_health(&mut self, session: &str) {
        self.sidebar.side(session).cursor = Some(Owner::Health);
        self.dirty_session(session);
    }

    /// A key in the sidebar with its cursor on the mark: Enter or Space
    /// opens the box of what stopped, as a click does, and Tab goes on to
    /// the first stop. Gives whether it took the key.
    pub(crate) fn sidebar_health_key(
        &mut self,
        client: ClientId,
        session: &str,
        cursor: &Owner,
        key: Key,
    ) -> bool {
        if *cursor != Owner::Health {
            return false;
        }
        let k = key.normalized();
        let tab_focus = settings::is_on(SettingKey::TAB_FOCUS);
        match k.code {
            KeyCode::Enter => self.health_box(client),
            KeyCode::Char(' ') if k.mods.is_empty() => self.health_box(client),
            KeyCode::Tab if tab_focus => self.sidebar_move(session, 0),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_save_stopped_says_how_old_the_last_one_is() {
        assert_eq!(saves(None), None);
        let p = saves(Some(Duration::from_secs(7 * 60 + 20))).unwrap();
        assert_eq!(p.what, "saves 7m old");
        assert!(p.look.contains("server.log"), "{}", p.look);
    }

    #[test]
    fn stuck_lookups_are_named_by_their_views() {
        let named: Vec<String> = lookups(&["CI", "Tickets"], Duration::from_secs(300))
            .into_iter()
            .map(|p| p.what)
            .collect();
        assert_eq!(named, ["CI not updating", "Tickets not updating"]);
    }

    #[test]
    fn a_connector_down_is_named_for_two_hours_or_until_it_answers() {
        let now = 10 * CONNECTOR_FOR_MS;
        let status = json!({
            "Slack": { "ok": false, "at": now - 1000, "message": "Run /mcp" },
            "Fathom": { "ok": false, "at": now - CONNECTOR_FOR_MS - 1 },
            "Notion": { "ok": true, "at": now },
            "Google Calendar": { "ok": false, "at": now },
        });
        let named: Vec<(String, String)> = connectors(status.as_object().unwrap(), now)
            .into_iter()
            .map(|p| (p.what, p.look))
            .collect();
        assert_eq!(
            named,
            [
                ("Slack not connected".to_string(), "Run /mcp".to_string()),
                (
                    "Google Calendar not connected".to_string(),
                    "Reconnect it with /mcp in a Claude tab".to_string()
                ),
            ]
        );
    }

    #[test]
    fn githubs_limit_is_named_under_a_fifth_of_the_hour() {
        let limit = |remaining| github::Limit {
            remaining,
            limit: 5000,
            reset: 1_000 + 30 * 60,
        };
        let now = jiff::Zoned::now();
        assert_eq!(github_limit(None, &now), None);
        assert_eq!(github_limit(Some(limit(1000)), &now), None);
        let p = github_limit(Some(limit(600)), &now).unwrap();
        assert_eq!(p.what, "GitHub: 12% of the hour left");
        let at = when::clock(limit(600).reset * 1000, &now);
        assert!(p.look.ends_with(&format!("resets at {at}")), "{}", p.look);
    }
}
