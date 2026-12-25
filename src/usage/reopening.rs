//! Reopening what the Reopen view lists: a closed tab, a past session, or the
//! last tab closed (M-T), each in a tab of its own with its Claude resumed.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::serve::{SEALED_REVIEW, SEALED_REVIEW_FETCH, ViewKind};
use super::{Usage, UsageEvent};
use crate::mux::part::Ctx;
use crate::mux::server::{ClientId, Event};
use crate::mux::{PaneId, TabId};
use crate::paths;

/// How long after a tab reopens its `claude --resume` is typed: its shell
/// has drawn its prompt by then (persist.rs's wait).
const TYPE_AFTER: Duration = Duration::from_millis(500);
/// How long a resumed conversation's Claude has to say it runs it.
pub(super) const RESUME_WITHIN: Duration = Duration::from_secs(60);

impl Usage {
    /// A conversation is being resumed in `tab`, so the Reopen view drops it
    /// at once rather than offer it a second time.
    fn is_resuming(&mut self, ctx: &mut dyn Ctx, tab: TabId, session: Option<&str>) {
        self.resuming
            .retain(|_, (_, since)| since.elapsed() < RESUME_WITHIN);
        if let Some(session) = session {
            self.resuming.insert(tab, (session.into(), Instant::now()));
        }
        self.closings_changed(ctx);
    }

    /// Reopens a closed tab, by its item's id, in the session `client`
    /// shows: in its directory (home when that is gone), with the name it
    /// was given, and its Claude resumed in its shell. Gives the tab, and
    /// what to say once mission control has closed (a sealed review's try
    /// that couldn't start).
    pub fn reopen_closed(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        key: &str,
    ) -> Result<(TabId, Option<String>), String> {
        let state = paths::state_dir();
        let Some(closing) = self.closed.find(&state, key, &ctx.closed_pin_list()) else {
            return Err("That tab isn't in the closed list any more.".into());
        };
        let session = ctx
            .clients()
            .get(&client)
            .map(|c| c.session.clone())
            .or_else(|| ctx.sessions().first().map(|s| s.name.clone()))
            .ok_or("No session to open it in.")?;
        let dir = closing
            .path
            .clone()
            .filter(|p| p.is_dir())
            .unwrap_or_else(paths::home);
        // A worktree of someone else's PR, kept by a build before the
        // review tab's record was its main clone's: no shell or Claude
        // there (src/trust.rs).
        if crate::trust::in_review_dir(&dir) {
            return Err(crate::trust::refusal(&dir));
        }
        let (tab, pane) = ctx
            .new_tab(
                &session,
                Some(dir),
                None,
                closing.tab_name.clone(),
                crate::mux::server::Opened::Front,
            )
            .map_err(|e| format!("Couldn't open it: {e:#}"))?;
        ctx.give_pin_back(
            tab,
            Some(closing.at),
            closing.session.as_deref(),
            &closing.name,
            closing.path.as_deref(),
        );
        // A pinned shell tab's own row goes once it is reopened, so it
        // never comes back as its directory's once the tab closes again.
        if key.starts_with("closed:") {
            self.closed.remove(&state, key, closing.at);
        }
        // A sealed review stays one, so closing it again keeps its try.
        if let Some(sealed) = &closing.sealed
            && let Some(t) = ctx.tab_mut(tab)
        {
            t.opts
                .insert(SEALED_REVIEW.into(), sealed.to_string_lossy().into_owned());
            if closing.sealed_fetch {
                t.opts.insert(SEALED_REVIEW_FETCH.into(), "1".into());
            }
        }
        // The review tab about its PR's worktree again, while that is there.
        if let Some(about) = closing.tab_dir.as_ref().filter(|d| d.is_dir())
            && let Some(t) = ctx.tab_mut(tab)
        {
            t.opts.insert(
                crate::mux::server::TAB_DIR.into(),
                about.to_string_lossy().into_owned(),
            );
            ctx.dirty_tab(tab);
            ctx.name_tab(tab);
        }
        if let Some(text) = super::closed::resume_line(
            closing.session.as_deref(),
            crate::setup::plugin::statusline_wanted,
        ) {
            ctx.send_later(
                TYPE_AFTER,
                Event::to::<Usage>(UsageEvent::Type { pane, text }),
            );
        }
        let note = closing
            .sealed
            .as_ref()
            .and_then(|worktree| self.reopen_sealed(ctx, pane, worktree, closing.sealed_fetch));
        self.is_resuming(ctx, tab, closing.session.as_deref());
        Ok((tab, note))
    }

    /// A sealed review reopened: the PR's code tried again in a sealed try
    /// (`switchboard try --sealed --detached`, with `--fetch` when the
    /// review's try fetched the PR's crates), typed into a shell split
    /// beside its Claude, so what it prints stays; on a computer with no
    /// sandbox, or with the worktree gone, only its Claude is resumed,
    /// which it gives back to say.
    fn reopen_sealed(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        worktree: &std::path::Path,
        fetch: bool,
    ) -> Option<String> {
        if let Err(why) = crate::platform::sandbox_ready() {
            return Some(format!("Only the review's Claude was resumed: {why}"));
        }
        if !worktree.is_dir() {
            return Some(format!(
                "Only the review's Claude was resumed: {} is gone.",
                paths::tilde(worktree)
            ));
        }
        let Ok(beside) = ctx.split(pane, crate::mux::Direction::Right, None, None, None, true)
        else {
            return Some("Only the review's Claude was resumed: no room beside it.".into());
        };
        let quoted = format!("'{}'", worktree.to_string_lossy().replace('\'', "'\\''"));
        ctx.send_later(
            TYPE_AFTER,
            Event::to::<Usage>(UsageEvent::Type {
                pane: beside,
                text: format!(
                    "switchboard try --sealed{} --detached {quoted}\r",
                    if fetch { " --fetch" } else { "" }
                ),
            }),
        );
        None
    }

    /// Resumes a past Claude session in a new tab in the folder Claude finds
    /// it from (its project's), never in someone else's PR's worktree.
    pub fn resume_session(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        id: &str,
    ) -> Result<TabId, String> {
        let Some(row) = self.sessions.iter().find(|s| s.id == id).cloned() else {
            return Err("That session isn't in the list any more.".into());
        };
        let Some(text) =
            super::closed::resume_line(Some(&row.id), crate::setup::plugin::statusline_wanted)
        else {
            return Err("That session can't be resumed.".into());
        };
        // Where Claude finds the conversation: the folder its project is
        // named from, and nowhere else.
        let dir = Some(PathBuf::from(&row.resume))
            .filter(|p| !row.resume.is_empty() && p.is_dir())
            .ok_or("That session's folder is gone, so Claude can't find it to resume.")?;
        if crate::trust::in_review_dir(&dir) {
            return Err(crate::trust::refusal(&dir));
        }
        let session = ctx
            .clients()
            .get(&client)
            .map(|c| c.session.clone())
            .or_else(|| ctx.sessions().first().map(|s| s.name.clone()))
            .ok_or("No session to open it in.")?;
        let (tab, pane) = ctx
            .new_tab(
                &session,
                Some(dir),
                None,
                None,
                crate::mux::server::Opened::Front,
            )
            .map_err(|e| format!("Couldn't open it: {e:#}"))?;
        ctx.give_pin_back(tab, None, Some(&row.id), "", None);
        ctx.send_later(
            TYPE_AFTER,
            Event::to::<Usage>(UsageEvent::Type { pane, text }),
        );
        self.is_resuming(ctx, tab, Some(&row.id));
        Ok(tab)
    }

    /// M-T: reopens the newest closed tab of the Reopen view (one in a
    /// review worktree passed over, as `reopen_closed` refuses it) and takes
    /// it out of the list, so pressing again reopens the one closed before.
    pub fn reopen_last(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let state = paths::state_dir();
        let newest = self
            .reopen_view(ctx)
            .items
            .into_iter()
            .filter(|item| super::reopen::of(item).is_some() && !super::reopen::is_session(item))
            .find(|item| match &item.target {
                crate::items::Target::Dir(dir) => !crate::trust::in_review_dir(dir),
                _ => true,
            });
        let Some(item) = newest else {
            ctx.say(Some(client), "No closed tab to reopen.");
            return;
        };
        let closed_at = self
            .closed
            .find(&state, &item.id, &ctx.closed_pin_list())
            .map(|c| c.at);
        match self.reopen_closed(ctx, client, &item.id) {
            Ok((_, note)) => {
                if let Some(at) = closed_at {
                    self.closed.remove(&state, &item.id, at);
                }
                self.closings_changed(ctx);
                if let Some(note) = note {
                    ctx.say(Some(client), &note);
                }
            }
            Err(e) => ctx.say(Some(client), &e),
        }
    }

    /// Removes a closed tab from the view, up to when it closed, or a past
    /// session, up to when it was last used.
    pub fn remove_closed(&mut self, ctx: &mut dyn Ctx, key: &str) {
        let state = paths::state_dir();
        // Up to the newest of its closing and its session's last use, so a
        // conversation resumed elsewhere since it closed goes too.
        let closing = self.closed.find(&state, key, &ctx.closed_pin_list());
        // Its number, if it was pinned, is free again.
        match &closing {
            Some(c) => {
                ctx.drop_closed_pin(Some(c.at), c.session.as_deref(), &c.name, c.path.as_deref())
            }
            None => ctx.drop_closed_pin(None, Some(key), "", None),
        }
        let closed = closing.map(|c| c.at);
        let used = self
            .sessions
            .iter()
            .find(|s| s.id == key)
            .map(|s| s.when * 1000);
        let until = closed.max(used);
        if let Some(at) = until {
            self.closed.remove(&state, key, at);
        }
        self.refresh(ctx, ViewKind::Reopen);
    }
}
