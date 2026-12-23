//! What the server keeps of the tabs for a frontend that isn't in front of
//! their screens, the phone app and the core protocol's: the pictures each
//! Claude pane's Claude showed with `switchboard look` (`looks`), the newest
//! `looks::MOST`, handed over to a new build with the panes, and the reads of
//! a tab's PR and ticket again (`tab_reads`). Which of them a phone is shown
//! is Settings' to say where it is sent them, never here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::{images, looks, tab_reads};
use crate::mux::part::{Ctx, Part, To};
use crate::mux::upgrade::Handover;
use crate::mux::{PaneId, TabId};
use crate::tabs::prs::TabPr;
use crate::util;

#[derive(Default)]
pub struct Shown {
    looks: HashMap<PaneId, Vec<looks::Kept>>,
    /// Shared with the work off the task that starts and answers them.
    reads: Arc<Mutex<tab_reads::Reads>>,
}

#[derive(Debug)]
pub enum ShownEvent {
    /// A tab's Claude showed pictures with `look`, copied to be kept.
    Looked { pane: PaneId, kept: looks::Kept },
    /// A read of a tab's PR or ticket again answered, for the other parts to
    /// hear of.
    Read,
}

impl Part for Shown {
    fn name(&self) -> &'static str {
        "what the tabs' Claudes showed"
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        let Ok(event) = event.downcast::<ShownEvent>() else {
            return;
        };
        if let ShownEvent::Looked { pane, kept } = *event
            && ctx.pane(pane).is_some()
        {
            let all = self.looks.entry(pane).or_default();
            all.push(kept);
            let over = all.len().saturating_sub(looks::MOST);
            all.drain(..over);
        }
    }

    fn hand_over(&self, handover: &mut Handover) {
        let kept = self.looks.iter();
        handover.phone_looks = kept.map(|(pane, kept)| (*pane, kept.clone())).collect();
    }

    fn take_up(&mut self, ctx: &mut dyn Ctx, handover: &Handover) {
        for (id, kept) in &handover.phone_looks {
            if ctx.pane(*id).is_some() {
                self.looks.insert(*id, kept.clone());
            }
        }
    }

    fn pane_closed(&mut self, pane: PaneId) {
        self.looks.remove(&pane);
    }
}

impl Shown {
    /// Keeps the pictures `look` showed in a tab whose Claude has a
    /// transcript: the ones a frontend can draw among `files`, copied into
    /// the images folder off the server's task (none from a PR's untrusted
    /// worktree), and kept on the tab's Claude pane. Old ones are removed on
    /// the way, whether or not the phone app, which does too, ever runs.
    pub(crate) fn look(ctx: &dyn Ctx, tab: Option<TabId>, files: Vec<PathBuf>, before_after: bool) {
        let Some(pane) = tab.and_then(|t| ctx.tab_claude_pane(t)) else {
            return;
        };
        let Some(transcript) = ctx
            .sidebar_row(pane)
            .filter(|r| r.claude)
            .and_then(|r| r.transcript.clone())
        else {
            return;
        };
        let number = tab.map_or(0, |t| ctx.tab_number(t));
        let at = util::now_ms();
        let tx = ctx.to::<Shown>();
        tokio::task::spawn_blocking(move || {
            let files: Vec<PathBuf> = files
                .into_iter()
                .filter(|f| !f.parent().is_some_and(crate::trust::is_untrusted))
                .collect();
            images::prune(&images::dir(), std::time::SystemTime::now());
            if let Some(look) = looks::copy(&images::dir(), &files, number, before_after, at) {
                let kept = looks::Kept { transcript, look };
                tx.send(ShownEvent::Looked { pane, kept });
            }
        });
    }

    /// What reads a PR or a ticket again (`Reader`), at once with `again`.
    pub(crate) fn reader(&self, ctx: &dyn Ctx, again: bool) -> Reader {
        Reader {
            reads: self.reads.clone(),
            tx: ctx.to::<Shown>(),
            again,
        }
    }

    /// What is known of the reads into a view's cache file (`Reads::json`).
    pub(crate) fn read_said(&self, file: &std::path::Path) -> Value {
        let reads = self.reads.lock().unwrap_or_else(|e| e.into_inner());
        reads.json(file, None)
    }

    /// The panes whose Claude showed a picture, by its name.
    pub(crate) fn showing(&self, name: &str) -> Vec<PaneId> {
        let shows = |k: &looks::Kept| k.look.images.iter().any(|i| i == name);
        let panes = self.looks.iter().filter(|(_, kept)| kept.iter().any(shows));
        panes.map(|(pane, _)| *pane).collect()
    }

    /// The pictures a pane's Claude showed in the conversation `transcript`
    /// holds.
    pub(crate) fn looks_in(&self, pane: PaneId, transcript: &Path) -> Vec<&looks::Look> {
        let kept = self.looks.get(&pane).into_iter().flatten();
        kept.filter(|k| k.transcript == transcript)
            .map(|k| &k.look)
            .collect()
    }

    /// How many reads have answered, so a view open on the phone knows to
    /// ask for itself again.
    #[cfg(feature = "phone")]
    pub(crate) fn reads_answered(&self) -> u64 {
        self.reads.lock().map_or(0, |r| r.answered)
    }

    /// What the lookups last said of the tab's PR.
    pub(crate) fn pr_facts<'a>(
        ctx: &'a dyn Ctx,
        tab: TabId,
        pr: &TabPr,
    ) -> Option<&'a crate::facts::PrFacts> {
        ctx.tab_pr_facts(pr).or_else(|| {
            ctx.facts()
                .get(&tab)
                .and_then(|f| f.pr.as_ref())
                .filter(|f| f.number == pr.number)
        })
    }

    /// What reads a tab's PR again: by its number when it isn't the
    /// branch's, as M-v opens it, else the branch's.
    pub(crate) fn pr_doc(ctx: &dyn Ctx, tab: TabId) -> Option<tab_reads::Doc> {
        match ctx.tab_current_pr_elsewhere(tab) {
            Some(pr) => pr
                .repo
                .map(|repo| tab_reads::Doc::Numbered(repo, pr.number)),
            None => Self::dir_of(ctx, tab).map(tab_reads::Doc::Branch),
        }
    }

    /// The tab's ticket. One of a service turned off only when it was chosen
    /// for the tab, as its row lists it (`ticket_short_any`), so its view
    /// shows the copy last read and says it isn't read again.
    pub(crate) fn tab_ticket(ctx: &dyn Ctx, tab: TabId) -> Option<crate::tickets::Ticket> {
        let chosen = || {
            let kept = ctx.tab(tab)?.opts.get(crate::views::TAB_TICKET)?;
            crate::tickets::Ticket::parse(kept)
        };
        Self::dir_of(ctx, tab)
            .and_then(|d| ctx.tab_ticket_at(tab, &d))
            .filter(|t| t.source().is_on())
            .or_else(chosen)
    }

    fn dir_of(ctx: &dyn Ctx, tab: TabId) -> Option<PathBuf> {
        ctx.tab_path(tab)
            .map(std::path::Path::to_path_buf)
            .or_else(|| ctx.pane_dir(ctx.tab_claude_pane(tab)?))
    }
}

/// What reads a tab's PR or ticket again off the server's
/// task: the reads shared with `Shown`, and its events' sender.
pub(crate) struct Reader {
    reads: std::sync::Arc<std::sync::Mutex<tab_reads::Reads>>,
    tx: To<Shown>,
    /// "Read it again": at once, whatever the minute.
    again: bool,
}

impl Reader {
    /// `doc` read again in the background when it is due and its service
    /// is on, its answer kept in `file`, its view's cache file, and the
    /// parts told once it answers (`ShownEvent::Read`); what the view
    /// says of the read now (`Reads::json`).
    pub(crate) fn read(self, doc: tab_reads::Doc, file: &std::path::Path) -> Value {
        let refused = doc.refused();
        let mut reads = self.reads.lock().unwrap_or_else(|e| e.into_inner());
        let runs = tokio::runtime::Handle::try_current().is_ok();
        if refused.is_none() && runs && reads.start(file, self.again, std::time::Instant::now()) {
            let (shared, tx, file) = (self.reads.clone(), self.tx, file.to_path_buf());
            tokio::spawn(async move {
                let read = match doc.fetch().await {
                    Ok(copy) => tab_reads::keep(&file, &copy),
                    Err(why) => Err(why),
                };
                // The lookups look again too, as they do when M-v opens, so
                // the PR's row and the sidebar agree with what was read.
                if read.is_ok() && !matches!(doc, tab_reads::Doc::Ticket(_)) {
                    util::append_quietly(crate::paths::state_dir().join("github"), "\n");
                }
                shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .answer(&file, read);
                tx.send(ShownEvent::Read);
            });
        }
        reads.json(file, refused)
    }
}
