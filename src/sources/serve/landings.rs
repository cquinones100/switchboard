//! The landings on the server: mission control's Landing view, built
//! from what the lookups last read.

use crate::facts::PrState;
use crate::items::{Item, ViewData};
use crate::mux::server::Server;
use crate::settings::{self, Key};
use crate::sources::{LANDING, PRS, Sources, enabled, landing, queues};

impl Server {
    /// Mission control's Landing view, with the view_landing setting on:
    /// there only while something lands in a repository a tab is in, while a
    /// default branch's full tests have failed, while `keep` (a client has it in front, so it doesn't vanish under you once
    /// the last landing ends), or while the merge queues can't be asked of
    /// GitHub, saying why. Built from what the server holds: the landing
    /// queues last read, the merge queues last asked about, and the tabs.
    pub fn landing_view(&mut self, keep: bool) -> Option<ViewData> {
        if !enabled(LANDING) {
            return None;
        }
        let github = settings::is_on(Key::GITHUB);
        let status = self
            .part::<Sources>()
            .views
            .get(LANDING)
            .cloned()
            .unwrap_or_default();
        let infos = self.source_tabs();
        let models = self.sidebar_all_tabs();
        let board = self.part::<Sources>().view(PRS);
        let merged_at = |repo: Option<&str>, number: Option<u64>| {
            let is_it = |i: &&Item| {
                let pr = &i.data["pr"];
                number.is_some() && pr["number"].as_u64() == number && pr["repo"].as_str() == repo
            };
            let merged = board?
                .items
                .iter()
                .filter(|i| i.group.as_deref() == Some("Merged"));
            merged.filter(|i| is_it(i)).find_map(|i| i.time)
        };
        let tabs: Vec<landing::ViewTab> = models
            .iter()
            .map(|t| landing::ViewTab {
                id: t.id,
                index: t.index,
                name: t.name.clone(),
                waiting: t.state == crate::sidebar::model::TabState::Waiting,
                working: t.state.busy(),
                merged_at: merged_at(t.pr_repo.as_deref(), t.pr),
                // Kept only while queue-and-clean lands it, its PR the
                // repository's own: a merged PR's worktree left open
                // otherwise isn't landing.
                landed: t
                    .pr
                    .filter(|_| {
                        github
                            && t.pr_state == Some(PrState::Merged)
                            && t.loop_skill.as_deref() == Some("queue")
                    })
                    .zip(self.part::<Sources>().landing.linked.get(&t.id).cloned())
                    .filter(|(_, common)| {
                        self.part::<Sources>().landing.repos.iter().any(|r| {
                            r.common == *common
                                && r.repo
                                    .as_deref()
                                    .zip(t.pr_repo.as_deref())
                                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                        })
                    }),
            })
            .collect();
        let by_repo = &self.part::<Sources>().queues.by_repo;
        let queued = |repo: &str| -> Vec<Item> {
            if !github {
                return Vec::new();
            }
            let one: std::collections::BTreeMap<String, queues::Queue> = by_repo
                .iter()
                .filter(|(r, _)| r.eq_ignore_ascii_case(repo))
                .map(|(r, q)| (r.clone(), q.clone()))
                .collect();
            queues::queue_items(&one, &infos)
        };
        let items =
            landing::view_items(&self.part::<Sources>().landing.repos, &queued, &tabs, keep);
        let unanswered = &self.part::<Sources>().queues.unanswered;
        let error = github
            .then(|| {
                status.error.clone().or_else(|| {
                    (!unanswered.is_empty()).then(|| {
                        format!(
                            "GitHub couldn't say what is in the merge queue of {}.",
                            unanswered.join(", ")
                        )
                    })
                })
            })
            .flatten();
        let setup = status.setup.clone().filter(|_| github);
        if items.is_empty() && !keep && error.is_none() && setup.is_none() {
            return None;
        }
        Some(ViewData {
            items,
            setup,
            error,
            empty: Some("Nothing is landing now.".into()),
            at: Some(status.at.unwrap_or(1)),
            ..ViewData::default()
        })
    }
}
