//! Switchboard's restart on the latest main, as the `restart` part holds it.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::action::Progress;

/// Switchboard's restart on the latest main, which builds it first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restart {
    /// When it began, or the new build took over.
    pub started: Millis,
    /// What is built, once known: "main at 1a2b3c4".
    pub head: Option<String>,
    pub state: RestartState,
    /// Every step there is, in order; none once it is done.
    pub steps: Vec<RestartStep>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RestartState {
    Going {
        stage: RestartStage,
        /// The crates built, of how many the last build counted, while it
        /// builds; none the first time.
        built: Option<Progress>,
    },
    Done {
        commit: String,
    },
    Failed {
        /// Whether cargo failed, rather than what comes before it.
        cargo: bool,
        why: String,
        /// Cargo's own lines on its errors.
        lines: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartStage {
    /// The clone is brought up to date.
    Update,
    Build,
    Install,
    Restart,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestartStep {
    pub stage: RestartStage,
    pub state: RestartStepState,
    /// "3 commits, 2s", "212 of ~415".
    pub detail: String,
    /// Since when it is going.
    pub since: Option<Millis>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartStepState {
    ToCome,
    Going,
    Done,
    Failed,
}
