//! What the Work map holds: a repository at a time, the worktrees and tabs
//! its items are.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::state::ItemState;

/// A piece of work of the Work map: a worktree and the tab in it, a second
/// tab in one, or a tab in none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapWork {
    /// Its repository's `key` in `ViewHolds::WorkMap`.
    pub repository: String,
    /// The worktree's directory, the same for every tab in it; none for a
    /// tab in no repository.
    pub worktree: Option<String>,
    /// Its branch, or its directory's name where none is checked out.
    pub branch: String,
    /// Its directory, as it is shown ("~/code/web").
    pub place: String,
    /// None until it was the chosen item, as only that one is counted.
    pub counts: Option<BranchCounts>,
    pub pr: Option<WorkPr>,
    /// The ticket its branch names, as it is shown ("ABC-12", "#12").
    pub ticket: Option<String>,
    /// The last prompt Claude was given there.
    pub prompt: String,
    /// When Claude's last turn there was, or the worktree was last used.
    pub used_at: Option<Millis>,
    /// Whether its PR has merged and no tab is in it.
    pub merged: bool,
}

/// A branch's commits, none where git couldn't count them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchCounts {
    /// How many it has that the default branch doesn't.
    pub ahead: Option<u32>,
    /// How many its upstream doesn't have; none with no upstream.
    pub to_push: Option<u32>,
}

/// The PR of a piece of work, whose id is its item's `pr`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkPr {
    pub number: u64,
    /// Where it stands ("3 of 5 checks", "Approved").
    pub words: String,
    pub state: ItemState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkRepository {
    /// What its items' `MapWork` name it by.
    pub key: String,
    /// "Other tabs" for the tabs in none.
    pub name: String,
    /// Its main clone's directory, as it is shown; none for the tabs in none.
    pub place: Option<String>,
    /// How its work lands, in words, once that is set.
    pub lands: Option<String>,
}
