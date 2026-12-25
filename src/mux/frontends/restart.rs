//! Switchboard's restart on the latest main as the protocol gives it, from
//! what the terminals' build row shows (src/mux/build_row.rs). A frontend is
//! told since when a step goes rather than for how long, so nothing is sent
//! as the seconds pass, and each step as it comes, since the last ones before
//! the restart are over sooner than the other parts are worked out (`SETTLE`).

use std::time::Instant;

use switchboard_protocol::Millis;
use switchboard_protocol::action::Progress;
use switchboard_protocol::restart::{
    Restart, RestartStage, RestartState, RestartStep, RestartStepState,
};
use switchboard_protocol::state::Part as Followed;

use super::limits::Audience;
use super::{Frontends, state};
use crate::mux::build_row::{Build, Shown, Stage};
use crate::mux::server::Server;
use crate::mux::upgrade::Upgrade;

/// An instant of a build's on the clock, by when it started rather than by an
/// instant of the server's, which stands still while the computer sleeps.
fn moment(build: &Build, at: Instant) -> Millis {
    let after = at.saturating_duration_since(build.started);
    build.at + after.as_millis() as Millis
}

fn stage_of(stage: Stage) -> RestartStage {
    match stage {
        Stage::Fetch => RestartStage::Update,
        Stage::Build => RestartStage::Build,
        Stage::Install => RestartStage::Install,
        Stage::Restart => RestartStage::Restart,
    }
}

fn steps_of(build: &Build, has_failed: bool) -> Vec<RestartStep> {
    let on = build.stage();
    let steps = build.steps().into_iter();
    steps
        .map(|step| RestartStep {
            stage: stage_of(step.stage),
            state: if step.stage < on {
                RestartStepState::Done
            } else if step.stage > on {
                RestartStepState::ToCome
            } else if has_failed {
                RestartStepState::Failed
            } else {
                RestartStepState::Going
            },
            detail: step.detail,
            since: step
                .since
                .filter(|_| !has_failed)
                .map(|at| moment(build, at)),
        })
        .collect()
}

/// What the build row shows, as of `now`: none once a restart's line has had
/// its time.
fn restart_of(shown: &Shown, now: Instant) -> Option<Restart> {
    shown.row(now)?;
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let (build, state) = match shown {
        Shown::Restarted { hash, at, .. } => {
            return Some(Restart {
                started: *at,
                head: None,
                state: RestartState::Done {
                    commit: hash.clone(),
                },
                steps: Vec::new(),
            });
        }
        Shown::Building(build) => (
            build,
            RestartState::Going {
                stage: stage_of(build.stage()),
                built: build.meter().map(|(done, of)| Progress {
                    done: count(done),
                    of: count(of),
                }),
            },
        ),
        Shown::Failed { build, why, lines } => (
            build,
            RestartState::Failed {
                cargo: !lines.is_empty(),
                why: why.clone(),
                lines: lines.clone(),
            },
        ),
    };
    let has_failed = matches!(state, RestartState::Failed { .. });
    Some(Restart {
        started: build.at,
        head: Some(build.head.clone()).filter(|h| !h.is_empty()),
        state,
        steps: steps_of(build, has_failed),
    })
}

impl Server {
    pub(super) fn restart_part(&self) -> Option<Restart> {
        let shown = self.part::<Upgrade>().shown.as_ref()?;
        restart_of(shown, Instant::now())
    }

    /// Sends what the restart shows now, where it differs, to those who
    /// follow it.
    pub(in crate::mux) fn frontends_restart_changed(&mut self) {
        if self.part::<Frontends>().keeps(&Followed::Restart) {
            let mut now = state::Now::default();
            self.frontends_work_out(Audience::Full, &Followed::Restart, &mut now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::build_row::RESTARTED_FOR;
    use crate::mux::latest::Report;
    use std::time::Duration;

    fn building(now: Instant) -> Build {
        let mut build = Build::new(true, now);
        let took = Duration::from_secs(2);
        build.take(
            Report::Fetched {
                commits: Some(3),
                took,
            },
            now + took,
        );
        build.take(
            Report::Building {
                dir: "/c/main".into(),
                head: "main at 1a2b3c4".into(),
                of: Some(415),
            },
            now + took,
        );
        build.take(Report::Built(212), now + took);
        build
    }

    fn states(restart: &Restart) -> Vec<RestartStepState> {
        restart.steps.iter().map(|s| s.state).collect()
    }

    #[test]
    fn a_build_says_its_stage_its_meter_and_each_step() {
        use RestartStepState::{Done, Going, ToCome};
        let now = Instant::now();
        let mut build = building(now);
        let later = now + Duration::from_secs(41);
        let restart = restart_of(&Shown::Building(build.clone()), later).unwrap();
        assert_eq!(
            restart.state,
            RestartState::Going {
                stage: RestartStage::Build,
                built: Some(Progress { done: 212, of: 415 }),
            }
        );
        assert_eq!(restart.head.as_deref(), Some("main at 1a2b3c4"));
        assert_eq!(states(&restart), [Done, Going, ToCome, ToCome]);
        assert_eq!(restart.steps[0].detail, "3 commits, 2s");
        assert_eq!(restart.steps[1].detail, "212 of ~415");
        assert_eq!(restart.steps[1].since, Some(restart.started + 2000));
        // Nothing to send as the seconds pass.
        let again = restart_of(
            &Shown::Building(build.clone()),
            later + Duration::from_secs(5),
        );
        assert_eq!(again, Some(restart));

        build.take(Report::Installing("/opt/bin/switchboard".into()), later);
        build.restarting = true;
        let restart = restart_of(&Shown::Building(build), later).unwrap();
        assert_eq!(
            restart.state,
            RestartState::Going {
                stage: RestartStage::Restart,
                built: None,
            }
        );
        assert_eq!(restart.steps[1].detail, "212 crates, 39s");
        assert_eq!(restart.steps[2].detail, "/opt/bin");
    }

    #[test]
    fn a_failure_says_why_and_a_restart_its_commit_for_its_time() {
        let now = Instant::now();
        let failed = Shown::Failed {
            build: building(now),
            why: "cargo build failed".into(),
            lines: vec!["error[E0308]: mismatched types".into()],
        };
        let restart = restart_of(&failed, now + Duration::from_secs(3600)).unwrap();
        assert!(
            matches!(&restart.state, RestartState::Failed { cargo: true, why, lines }
                if why == "cargo build failed" && lines.len() == 1)
        );
        assert_eq!(states(&restart)[1], RestartStepState::Failed);
        assert!(restart.steps.iter().all(|s| s.since.is_none()));

        let restarted = Shown::Restarted {
            hash: "abc1234".into(),
            at: 1000,
            until: now + RESTARTED_FOR,
        };
        let restart = restart_of(&restarted, now).unwrap();
        assert_eq!(
            restart.state,
            RestartState::Done {
                commit: "abc1234".into()
            }
        );
        assert_eq!(restart_of(&restarted, now + RESTARTED_FOR), None);
    }
}
