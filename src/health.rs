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
//! It is checked on the server's tick, which reads `connectors.json` (a file
//! of a few lines) and GitHub's last limit, and keeps the problems on
//! `Server`, which the sidebar and the header draw from, so nothing on the
//! drawing path reads a file or waits. With Settings' `health_light` off it
//! checks nothing and nothing is shown; the parts keep their own records
//! either way.

use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use crate::mux::server::{ClientId, Server};
use crate::settings::{self, Key};
use crate::sources::schedule;
use crate::ui::menu::{Menu, MenuOption};
use crate::{connector, integrations::github, paths, util};

/// The kind of the box of what stopped, which the tick finds open by.
const BOX: &str = "health";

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

/// The problems as the last tick found them, empty while all is well.
#[derive(Default)]
pub struct Health {
    pub problems: Vec<Problem>,
}

impl Health {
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
    let stopped = stopped?;
    let log = paths::tilde(paths::state_dir().join("server.log"));
    Some(Problem::new(
        "saves",
        format!("saves {}m old", stopped.as_secs() / 60),
        format!(
            "The layout's last save landed {}m ago; why the next didn't is in {log}",
            stopped.as_secs() / 60
        ),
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
                    "Its lookup has waited over {}m for an answer; the view shows what it last had",
                    after.as_secs().div_ceil(60)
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
pub fn github_limit(limit: Option<github::Limit>, now_secs: i64) -> Option<Problem> {
    let limit = limit?;
    let left = limit.left();
    (left < schedule::LOW).then(|| {
        let minutes = (limit.reset - now_secs).max(0).div_euclid(60) + 1;
        Problem::new(
            "GitHub",
            format!("GitHub: {}% of the hour left", (left * 100.0).floor()),
            format!("Its lookups slow down until the limit resets, in {minutes}m"),
        )
    })
}

impl Server {
    /// The health light's part of the server's tick: every problem found
    /// now, kept for what draws it, every client drawn again when they
    /// change.
    pub fn health_tick(&mut self) {
        let problems = if settings::is_on(Key::HEALTH_LIGHT) {
            let now = Instant::now();
            let after = schedule::stuck_after();
            saves(crate::mux::persist::stopped(self, now))
                .into_iter()
                .chain(lookups(&self.sources.stuck(now, after), after))
                .chain(connectors(&connector::read_status(), util::now_ms()))
                .chain(github_limit(github::tightest_limit(), util::now_secs()))
                .collect()
        } else {
            Vec::new()
        };
        if problems == self.health.problems {
            return;
        }
        let sources = |list: &[Problem]| list.iter().map(|p| p.source.clone()).collect::<Vec<_>>();
        let changed = sources(&problems) != sources(&self.health.problems);
        self.health.problems = problems;
        self.redraw_everywhere();
        if !changed {
            return;
        }
        // An open box follows what stopped (board 203): closed once all is
        // well, else drawn again with what stopped now while it is the box
        // in front, so one opened over it stays there. A count of minutes
        // going up alone leaves it, its cursor and its search, as it is.
        let well = self.health.problems.is_empty();
        let open: Vec<(ClientId, bool)> = self
            .clients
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
                self.close_overlays(client, BOX);
            }
            if !well && on_top {
                self.health_box(client);
            }
        }
    }

    /// The box listing each problem and where to look (board 203), from a
    /// click on the mark, its Tab stop or the palette: each problem an
    /// option, where to look under the options for the one chosen, as a
    /// menu shows what an option is.
    pub fn health_box(&mut self, client: ClientId) {
        if self.health.problems.is_empty() {
            let words = if settings::is_on(Key::HEALTH_LIGHT) {
                "Nothing has stopped."
            } else {
                "The health light is off in Settings (health_light)."
            };
            self.say(Some(client), words);
            return;
        }
        let options = self
            .health
            .problems
            .iter()
            .map(|p| {
                MenuOption::new(format!("● {}", p.what))
                    .about("Where to look", vec![(String::new(), p.look.clone())])
            })
            .collect();
        self.choose(
            client,
            Menu::new("Health", options).named(BOX),
            |_, _, _| {},
        );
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
        assert_eq!(github_limit(None, 1_000), None);
        assert_eq!(github_limit(Some(limit(1000)), 1_000), None);
        let p = github_limit(Some(limit(600)), 1_000).unwrap();
        assert_eq!(p.what, "GitHub: 12% of the hour left");
        assert!(p.look.contains("31m"), "{}", p.look);
    }
}
