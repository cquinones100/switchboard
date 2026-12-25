//! Closing every merged tab and removing its worktree, asked first: from the
//! Tabs view's and a merged tab's menus, and as the core protocol's
//! `close-merged-tabs` (src/mux/frontends/actions.rs). A worktree with
//! changes not committed is kept and said, and one a tab left open uses (a
//! second tab `M-t` opened in it, still at work) stays.

use std::future::Future;
use std::path::{Path, PathBuf};

use super::After;
use super::serve::merged_worktree;
use crate::mux::TabId;
use crate::mux::server::{ClientId, Server};
use crate::sidebar::model::{Rules, closes_as_merged};
use crate::ui::Confirm;
use crate::util;

/// Said when a yes comes once every tab has left Merged.
pub(crate) const NONE_LEFT: &str = "No merged tab is left to close: each left Merged.";

fn tabs_counted(n: usize) -> String {
    format!("{n} merged tab{}", if n == 1 { "" } else { "s" })
}

impl Server {
    /// The tabs under Merged now, in every session, as `session`'s Tabs view
    /// lists them to `client`: under its sidebar's repository filter, that
    /// one's alone.
    pub(crate) fn merged_tabs(&self, client: Option<ClientId>, session: &str) -> Vec<TabId> {
        let rules = Rules::now();
        let all = self.sidebar_all_marked(client, session).into_iter();
        all.filter(|t| !t.elsewhere && closes_as_merged(t, &rules))
            .map(|t| t.id)
            .collect()
    }

    /// Those a frontend's Tabs view lists: the ones of the session last used.
    pub(crate) fn merged_tabs_in_front(&self) -> Vec<TabId> {
        let draws = |id: &ClientId| self.own_view_in_front(*id).is_some();
        let client = self.clients.keys().copied().find(draws);
        let client = client.or_else(|| self.latest_client());
        let session = client.and_then(|id| self.clients.get(&id));
        self.merged_tabs(client, session.map_or("", |c| &c.session))
    }

    /// What closing them asks, and a line for each.
    pub(crate) fn close_merged_question(&self, list: &[TabId]) -> (String, Vec<String>) {
        let all = self.sidebar_all_tabs();
        let shown = all.iter().filter(|t| list.contains(&t.id));
        let shown = shown.map(|t| format!("{} {}", t.index, t.name)).collect();
        let counted = tabs_counted(list.len());
        let question = format!("Close {counted} and remove their worktrees?");
        (question, shown)
    }

    pub(super) fn close_merged(&mut self, client: ClientId, list: Vec<TabId>) {
        let (question, shown) = self.close_merged_question(&list);
        let question = Confirm::new(question).list(shown);
        self.ask(client, question, move |server, client, yes| {
            if !yes {
                return;
            }
            let Some(closed) = server.merged_closed(&list) else {
                return server.say(Some(client), NONE_LEFT);
            };
            let said = async move { Some(closed.await) };
            server.mission_busy(client, "Working on it", Some(After::Worktrees), said);
        });
    }

    /// Closes those of the tabs still under Merged (one back at work, pinned
    /// or waiting on you since the question was asked stays open), and gives
    /// what removes their worktrees, which says what came of it all; `None`
    /// with no tab left to close.
    pub(crate) fn merged_closed(
        &mut self,
        list: &[TabId],
    ) -> Option<impl Future<Output = String> + Send + use<>> {
        let rules = Rules::now();
        let all = self.sidebar_all_tabs().into_iter();
        let still_merged: Vec<TabId> = all
            .filter(|t| list.contains(&t.id) && closes_as_merged(t, &rules))
            .map(|t| t.id)
            .collect();
        if still_merged.is_empty() {
            return None;
        }
        let paths: Vec<PathBuf> = still_merged
            .iter()
            .filter_map(|t| self.tab_path(*t).map(Path::to_path_buf))
            .collect();
        let (_, let_go) = self.kill_tabs_saying(&still_merged);
        let open = crate::worktree_sweep::serve::Sweep::open(self);
        let counted = tabs_counted(still_merged.len());
        Some(async move {
            let removed = tokio::task::spawn_blocking(move || {
                let mut kept = Vec::new();
                for path in paths {
                    let Some((main, path)) = merged_worktree(&path) else {
                        continue;
                    };
                    if crate::worktree_sweep::is_open(&path, &open) {
                        continue;
                    }
                    let mut git = std::process::Command::new("git");
                    git.arg("-C").arg(main).arg("worktree");
                    if path.exists() {
                        git.arg("remove").arg(&path);
                    } else {
                        git.arg("prune");
                    }
                    if util::output_of(&mut git).is_err() {
                        let name = path.file_name();
                        kept.push(name.map_or_else(String::new, |f| f.to_string_lossy().into()));
                    }
                }
                kept
            });
            let kept = removed.await.unwrap_or_default();
            let mut said = format!("Closed {counted}");
            // The tabs it let go on before the worktrees kept, so a narrow
            // line cuts those first.
            if !let_go.is_empty() {
                said.push_str(&format!(".{let_go}"));
                if !kept.is_empty() {
                    said.push_str(" Kept");
                }
            } else if !kept.is_empty() {
                said.push_str("; kept");
            }
            if !kept.is_empty() {
                said.push_str(&format!(
                    " the worktree{} with uncommitted changes: {}",
                    if kept.len() == 1 { "" } else { "s" },
                    kept.join(", ")
                ));
            }
            if let_go.is_empty() || !kept.is_empty() {
                said.push('.');
            }
            said
        })
    }
}
