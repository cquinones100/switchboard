//! The parts as they were last sent, and what changed in them since.
//!
//! A part someone follows is kept once for each audience, worked out again
//! as the workspace changes (`Server::frontends_publish`) and compared with
//! what was sent (`changes`): a thing of its own at a time, by its id. Every
//! change takes the next number and is kept `KEEP` long, as the part is once
//! its last follower has gone, so a frontend that connects again within that
//! (`Last`) is sent only what it missed. One away longer, or with another
//! run's numbers, is sent the part whole.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use switchboard_protocol::ServerMessage;
use switchboard_protocol::frontend::Last;
use switchboard_protocol::server::Change;
use switchboard_protocol::state::{Holds, Part as Followed};

use super::limits::Audience;
use super::{Connection, ConnectionId, Frontends, grid, state};
use crate::mux::server::{Event, Server};
use crate::sources::Sources;

/// How long a change is kept for a frontend that lost its connection.
const KEEP: Duration = Duration::from_secs(60);

/// The most changes of one part kept: a pane's busy screen fills it in
/// seconds, and is cheaper sent whole.
const MOST: usize = 500;

/// The least time between two workings out of a part that takes some.
const SLOW: Duration = Duration::from_secs(1);

/// How long the notifications of a source that hasn't answered in a new build
/// stay listed.
pub(super) const SOURCES_ANSWER: Duration = Duration::from_secs(60);

/// How long a new build has to put the lookups' answers to the tabs before
/// the parts read from them are worked out without.
pub(super) const SETTLED: Duration = Duration::from_secs(10);

/// A part as one audience was last sent it.
pub(super) struct Kept {
    pub audience: Audience,
    pub part: Followed,
    is: Holds,
    /// The change a frontend must have had to be sent only the ones after.
    from: u64,
    changes: VecDeque<(u64, Instant, Change)>,
    worked_out: Instant,
    /// The version of the pane whose screen it is (`Pane::version`).
    version: Option<u64>,
    /// When it was last followed.
    followed: Instant,
}

impl Kept {
    fn new(audience: Audience, part: Followed, is: Holds, at: u64) -> Kept {
        Kept {
            audience,
            part,
            is,
            from: at,
            changes: VecDeque::new(),
            worked_out: Instant::now(),
            version: None,
            followed: Instant::now(),
        }
    }

    /// Which kept parts are the screen of a pane that has drawn since, but
    /// for one whose program is still at a frame it holds back.
    pub fn is_behind(server: &Server) -> impl Fn(&&Kept) -> bool {
        |kept| {
            let Followed::Grid { pane } = &kept.part else {
                return false;
            };
            let slot = server.panes.get(&crate::mux::PaneId(pane.0));
            slot.is_some_and(|slot| {
                kept.version != Some(slot.pane.version()) && slot.pane.sync_deadline().is_none()
            })
        }
    }

    /// Has a pane's screen worked out again though its program drew nothing.
    pub fn draw_again(&mut self) {
        self.version = None;
    }

    /// The changes after `change`, or `None` when they aren't all kept.
    fn since(&self, change: u64) -> Option<impl Iterator<Item = (u64, &Change)>> {
        (change >= self.from).then(|| {
            let after = self.changes.iter().filter(move |(n, ..)| *n > change);
            after.map(|(n, _, change)| (*n, change))
        })
    }

    fn add(&mut self, number: u64, change: Change) {
        self.changes.push_back((number, Instant::now(), change));
        self.let_go();
    }

    /// Lets go of the changes too old, or too many, to send again.
    fn let_go(&mut self) {
        let is_old = |at: &Instant| at.elapsed() > KEEP;
        while self.changes.len() > MOST || self.changes.front().is_some_and(|(_, at, _)| is_old(at))
        {
            if let Some((number, ..)) = self.changes.pop_front() {
                self.from = number;
            }
        }
    }

    /// Whether it takes reading files or many views to work out.
    fn is_slow(&self) -> bool {
        matches!(
            self.part,
            Followed::Views | Followed::Settings | Followed::Notifications
        )
    }
}

/// A part as it was last sent, and its changes with their ages, handed to a
/// new build.
#[derive(Serialize, Deserialize)]
pub(super) struct HandedKept {
    audience: Audience,
    part: Followed,
    is: Holds,
    from: u64,
    changes: Vec<(u64, u64, Change)>,
}

impl From<&Kept> for HandedKept {
    fn from(kept: &Kept) -> HandedKept {
        let changes = kept.changes.iter();
        let changes = changes.map(|(n, at, c)| (*n, at.elapsed().as_millis() as u64, c.clone()));
        HandedKept {
            audience: kept.audience,
            part: kept.part.clone(),
            is: kept.is.clone(),
            from: kept.from,
            changes: changes.collect(),
        }
    }
}

impl HandedKept {
    pub fn taken_up(self) -> Kept {
        let at = |ago: u64| {
            let ago = Duration::from_millis(ago);
            Instant::now().checked_sub(ago).unwrap_or_else(Instant::now)
        };
        let changes = self.changes.into_iter();
        Kept {
            changes: changes.map(|(n, ago, c)| (n, at(ago), c)).collect(),
            ..Kept::new(self.audience, self.part, self.is, self.from)
        }
    }
}

/// The things of a part by their ids: what the new ones add or change, then
/// what is gone.
fn things<T: PartialEq + Clone, I: PartialEq + Clone>(
    was: &[T],
    is: &[T],
    id: impl Fn(&T) -> &I,
    changed: impl Fn(T) -> Change,
    gone: impl Fn(I) -> Change,
) -> Vec<Change> {
    let new = is.iter().filter(|t| !was.contains(t)).cloned().map(changed);
    let left = was
        .iter()
        .map(&id)
        .filter(|i| !is.iter().any(|t| id(t) == *i));
    let left: Vec<Change> = left.cloned().map(gone).collect();
    new.chain(left).collect()
}

/// What takes a part from what it was to what it is.
pub(crate) fn changes(was: &Holds, is: &Holds) -> Vec<Change> {
    if was == is {
        return Vec::new();
    }
    match (was, is) {
        (
            Holds::Tabs {
                groups: old_groups,
                tabs: old,
            },
            Holds::Tabs { groups, tabs },
        ) => {
            // A group before the tabs filed under it.
            let regrouped = (old_groups != groups).then(|| Change::Groups {
                groups: groups.clone(),
            });
            let tabs = things(
                old,
                tabs,
                |t| &t.id,
                |tab| Change::Tab { tab },
                |tab| Change::TabGone { tab },
            );
            regrouped.into_iter().chain(tabs).collect()
        }
        (Holds::Panes { panes: was }, Holds::Panes { panes }) => things(
            was,
            panes,
            |p| &p.id,
            |pane| Change::Pane { pane },
            |pane| Change::PaneGone { pane },
        ),
        (Holds::Prompts { prompts: was }, Holds::Prompts { prompts }) => things(
            was,
            prompts,
            |p| &p.id,
            |prompt| Change::Prompt { prompt },
            |prompt| Change::PromptGone { prompt },
        ),
        (Holds::Prs { prs: was }, Holds::Prs { prs }) => things(
            was,
            prs,
            |p| &p.id,
            |pr| Change::Pr { pr },
            |pr| Change::PrGone { pr },
        ),
        (Holds::Tickets { tickets: was }, Holds::Tickets { tickets }) => things(
            was,
            tickets,
            |t| &t.id,
            |ticket| Change::Ticket { ticket },
            |ticket| Change::TicketGone { ticket },
        ),
        (Holds::Notes { notes: was }, Holds::Notes { notes }) => things(
            was,
            notes,
            |n| &n.id,
            |note| Change::Note { note },
            |note| Change::NoteGone { note },
        ),
        (Holds::Views { views: was }, Holds::Views { views }) => things(
            was,
            views,
            |v| &v.id,
            |view| Change::View { view },
            |view| Change::ViewGone { view },
        ),
        (Holds::Notifications { notifications: was }, Holds::Notifications { notifications }) => {
            things(
                was,
                notifications,
                |n| &n.id,
                |notification| Change::Notification { notification },
                |notification| Change::NotificationGone { notification },
            )
        }
        (Holds::Jobs { jobs: was }, Holds::Jobs { jobs }) => things(
            was,
            jobs,
            |j| &j.id,
            |job| Change::Job { job },
            |job| Change::JobGone { job },
        ),
        (Holds::Settings { settings: was }, Holds::Settings { settings })
            if was.len() == settings.len() =>
        {
            let changed = settings.iter().filter(|s| !was.contains(s)).cloned();
            changed.map(|setting| Change::Setting { setting }).collect()
        }
        (_, Holds::Actions { actions }) => vec![Change::Actions {
            actions: actions.clone(),
        }],
        (Holds::Grid { grid: was }, Holds::Grid { grid }) if grid::same_size(was, grid) => {
            vec![Change::Grid {
                grid: grid::change(was, grid),
            }]
        }
        (Holds::Conversation { conversation: was }, Holds::Conversation { conversation: is }) => {
            super::conversation::change(was, is).into_iter().collect()
        }
        (_, is) => vec![Change::Whole { part: is.clone() }],
    }
}

impl Frontends {
    /// Starts keeping a part, from a number of its own on: what it was while
    /// nobody kept it is in no change, so a frontend that last had it before
    /// is sent it whole.
    fn keep(&mut self, audience: Audience, part: &Followed, is: Holds, version: Option<u64>) {
        self.change += 1;
        let mut kept = Kept::new(audience, part.clone(), is, self.change);
        kept.version = version;
        self.kept.push(kept);
    }

    /// A part as it was last sent.
    pub(super) fn last_sent(&self, audience: Audience, part: &Followed) -> Option<&Holds> {
        self.kept(audience, part).map(|k| &k.is)
    }

    fn kept(&self, audience: Audience, part: &Followed) -> Option<&Kept> {
        let is_it = |k: &&Kept| k.audience == audience && k.part == *part;
        self.kept.iter().find(is_it)
    }

    pub(super) fn followers(&self, audience: Audience, part: &Followed) -> Vec<ConnectionId> {
        let follows = |c: &Connection| c.audience() == audience && c.follows.contains(part);
        let all = self.connections.iter();
        all.filter(|(_, c)| follows(c)).map(|(id, _)| *id).collect()
    }
}

impl Server {
    /// The parts a connection follows from now on: each it didn't sent
    /// whole, or only the changes missed of one in `last`, and those first,
    /// so its numbers only go up.
    pub(super) fn frontend_follows(
        &mut self,
        id: ConnectionId,
        parts: Vec<Followed>,
        last: Option<&Last>,
    ) {
        let f = self.part_mut::<Frontends>();
        let Some(connection) = f.connections.get_mut(&id) else {
            return;
        };
        let audience = connection.audience();
        let follows = &mut connection.follows;
        let new: Vec<Followed> = parts
            .iter()
            .filter(|p| !follows.contains(p))
            .cloned()
            .collect();
        follows.retain(|p| parts.contains(p));
        // Followed only once they are up to date, so no change is sent of a
        // part before the part itself.
        self.frontends_keep(audience, &new);
        let f = self.part_mut::<Frontends>();
        if let Some(connection) = f.connections.get_mut(&id) {
            connection.follows = parts;
        }
        if new.is_empty() {
            return;
        }
        let last = last.filter(|l| l.run == f.run && l.change <= f.change);
        let mut missed: Vec<(u64, Change)> = Vec::new();
        let mut whole = Vec::new();
        for part in &new {
            // One not known yet comes whole once it is.
            let Some(kept) = f.kept(audience, part) else {
                continue;
            };
            let since = last
                .filter(|l| l.parts.contains(part))
                .and_then(|l| kept.since(l.change));
            match since {
                Some(changes) => missed.extend(changes.map(|(n, c)| (n, c.clone()))),
                None => whole.push(kept.is.clone()),
            }
        }
        let change = f.change;
        missed.sort_by_key(|(number, _)| *number);
        for (change, to) in missed {
            let to = Box::new(to);
            self.frontend_send(id, ServerMessage::Changed { change, to });
        }
        if !whole.is_empty() {
            let parts = whole;
            self.frontend_send(id, ServerMessage::State { change, parts });
        }
    }

    /// Starts keeping the parts that aren't yet. One kept already is brought
    /// up to date first, so what is sent whole is the newest.
    fn frontends_keep(&mut self, audience: Audience, parts: &[Followed]) {
        let mut now = state::Now::default();
        for part in parts {
            let is_kept = self.part::<Frontends>().kept(audience, part).is_some();
            if is_kept {
                self.frontends_work_out(audience, part, &mut now);
                continue;
            }
            if let Some(is) = self.part_now(audience, part, &mut now) {
                let version = self.version_of(part);
                let f = self.part_mut::<Frontends>();
                f.keep(audience, part, is, version);
            }
        }
    }

    fn version_of(&self, part: &Followed) -> Option<u64> {
        let Followed::Grid { pane } = part else {
            return None;
        };
        let slot = self.panes.get(&crate::mux::PaneId(pane.0))?;
        Some(slot.pane.version())
    }

    /// Works every followed part out again, but the panes' screens, and
    /// sends each follower what changed.
    pub(super) fn frontends_publish(&mut self) {
        self.frontends_let_go();
        self.frontend_questions_settled();
        let f = self.part::<Frontends>();
        let mut wanted: Vec<(Audience, Followed)> = Vec::new();
        let followed = f
            .connections
            .values()
            .flat_map(|c| c.follows.iter().map(|p| (c.audience(), p.clone())));
        let kept = f.kept.iter().map(|k| (k.audience, k.part.clone()));
        for part in followed.chain(kept) {
            // A screen is sent as it is drawn, but for one not kept: a phone's
            // once Claude is back in its pane.
            let is_drawn =
                matches!(part.1, Followed::Grid { .. }) && f.kept(part.0, &part.1).is_some();
            if !is_drawn && !wanted.contains(&part) {
                wanted.push(part);
            }
        }
        let mut now = state::Now::default();
        let mut put_off = false;
        for (audience, part) in wanted {
            let is_too_soon = self
                .part::<Frontends>()
                .kept(audience, &part)
                .is_some_and(|k| k.is_slow() && k.worked_out.elapsed() < SLOW);
            if is_too_soon {
                put_off = true;
                continue;
            }
            self.frontends_work_out(audience, &part, &mut now);
        }
        if put_off && !self.part::<Frontends>().slow_due {
            self.part_mut::<Frontends>().slow_due = true;
            let due = super::FrontendsEvent::PublishSlow;
            self.send_later(SLOW, Event::to::<Frontends>(due));
        }
    }

    /// Whether a part taken up from the build before still waits for the
    /// lookups' answers, handed over with it, to be put to the tabs, for
    /// `SETTLED` at most.
    fn is_settling(&self, part: &Followed) -> bool {
        let taken_up = self.part::<Frontends>().settling;
        let is_theirs = matches!(part, Followed::Prs | Followed::Tickets | Followed::Views);
        is_theirs
            && taken_up.is_some_and(|at| at.elapsed() < SETTLED)
            && self.part::<Sources>().is_unread()
    }

    /// Works a part out again and sends its followers what changed; one just
    /// known goes to them whole. One the audience may no longer see (a pane
    /// Claude has left, for a phone) is let go of with its changes, so it
    /// comes whole if it may be seen again.
    pub(super) fn frontends_work_out(
        &mut self,
        audience: Audience,
        part: &Followed,
        now: &mut state::Now,
    ) {
        if self.may_follow(audience, part).is_err() {
            let kept = &mut self.part_mut::<Frontends>().kept;
            kept.retain(|k| k.audience != audience || k.part != *part);
            return;
        }
        if self.is_settling(part) && self.part::<Frontends>().kept(audience, part).is_some() {
            return;
        }
        if let Followed::Grid { pane } = part
            && audience == Audience::Full
        {
            self.name_pane_pictures(crate::mux::PaneId(pane.0));
        }
        let Some(is) = self.part_now(audience, part, now) else {
            return;
        };
        let version = self.version_of(part);
        let f = self.part_mut::<Frontends>();
        let to = f.followers(audience, part);
        let at = f
            .kept
            .iter()
            .position(|k| k.audience == audience && k.part == *part);
        let Some(at) = at else {
            f.keep(audience, part, is.clone(), version);
            let change = f.change;
            for id in to {
                let parts = vec![is.clone()];
                self.frontend_send(id, ServerMessage::State { change, parts });
            }
            return;
        };
        let mut sent = Vec::new();
        for change in changes(&f.kept[at].is, &is) {
            f.change += 1;
            f.kept[at].add(f.change, change.clone());
            sent.push((f.change, change));
        }
        f.kept[at].is = is;
        f.kept[at].worked_out = Instant::now();
        f.kept[at].version = version;
        for (change, to_it) in sent {
            for id in &to {
                let to = Box::new(to_it.clone());
                self.frontend_send(*id, ServerMessage::Changed { change, to });
            }
        }
    }

    /// Lets go of the parts nobody has followed for `KEEP`, and of those of
    /// a pane that is gone.
    fn frontends_let_go(&mut self) {
        let mut kept = std::mem::take(&mut self.part_mut::<Frontends>().kept);
        kept.retain_mut(|k| {
            let is_followed = !self
                .part::<Frontends>()
                .followers(k.audience, &k.part)
                .is_empty();
            if is_followed {
                k.followed = Instant::now();
            }
            k.let_go();
            let is_there = match &k.part {
                Followed::Grid { pane } | Followed::Conversation { pane } => {
                    self.panes.contains_key(&crate::mux::PaneId(pane.0))
                }
                _ => true,
            };
            is_there && k.followed.elapsed() < KEEP
        });
        self.part_mut::<Frontends>().kept = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use switchboard_protocol::action::{Job, Target};
    use switchboard_protocol::{JobId, TabId};

    fn job(id: u64, step: &str) -> Job {
        Job {
            id: JobId(id),
            action: None,
            about: Target::Tab { tab: TabId(1) },
            words: "Build".into(),
            step: step.into(),
            progress: None,
            started: 0,
            end: None,
        }
    }

    fn jobs(jobs: Vec<Job>) -> Holds {
        Holds::Jobs { jobs }
    }

    #[test]
    fn a_part_changes_a_thing_at_a_time() {
        let was = jobs(vec![job(1, "starting"), job(2, "starting")]);
        let is = jobs(vec![job(1, "building"), job(3, "starting")]);
        assert_eq!(
            changes(&was, &is),
            [
                Change::Job {
                    job: job(1, "building")
                },
                Change::Job {
                    job: job(3, "starting")
                },
                Change::JobGone { job: JobId(2) },
            ]
        );
        assert_eq!(changes(&is, &is), []);
    }

    #[test]
    fn a_part_kept_again_is_sent_whole_to_one_that_had_it_before() {
        let mut f = Frontends::default();
        let kept_from = |f: &Frontends| f.kept(Audience::Full, &Followed::Jobs).unwrap().from;
        f.keep(Audience::Full, &Followed::Jobs, jobs(Vec::new()), None);
        let had = f.change;
        assert_eq!(kept_from(&f), had);
        f.kept.clear();
        f.keep(Audience::Full, &Followed::Jobs, jobs(Vec::new()), None);
        let again = f.kept(Audience::Full, &Followed::Jobs).unwrap();
        assert!(again.since(had).is_none());
        assert!(again.since(f.change).is_some());
    }

    #[test]
    fn the_changes_kept_are_the_same_in_a_new_build() {
        let mut kept = Kept::new(Audience::Phone, Followed::Jobs, jobs(Vec::new()), 4);
        kept.add(5, Change::JobGone { job: JobId(1) });
        let written = serde_json::to_string(&HandedKept::from(&kept)).unwrap();
        let read: HandedKept = serde_json::from_str(&written).unwrap();
        let taken = read.taken_up();
        assert_eq!(
            (taken.audience, taken.part.clone()),
            (kept.audience, kept.part)
        );
        let since: Vec<_> = taken
            .since(4)
            .unwrap()
            .map(|(n, c)| (n, c.clone()))
            .collect();
        assert_eq!(since, [(5, Change::JobGone { job: JobId(1) })]);
        assert!(taken.since(3).is_none());
    }

    #[test]
    fn a_frontend_is_sent_the_changes_after_its_last_while_they_are_all_kept() {
        let mut kept = Kept::new(Audience::Full, Followed::Jobs, jobs(Vec::new()), 4);
        for number in 5..10 {
            kept.add(number, Change::JobGone { job: JobId(number) });
        }
        let since = |kept: &Kept, change| -> Option<Vec<u64>> {
            Some(kept.since(change)?.map(|(n, _)| n).collect())
        };
        assert_eq!(since(&kept, 4), Some(vec![5, 6, 7, 8, 9]));
        assert_eq!(since(&kept, 7), Some(vec![8, 9]));
        assert_eq!(since(&kept, 9), Some(Vec::new()));
        assert_eq!(since(&kept, 3), None, "from before it was kept");
        for number in 10..(10 + MOST as u64) {
            kept.add(number, Change::JobGone { job: JobId(number) });
        }
        assert_eq!(since(&kept, 8), None, "too many since");
        assert_eq!(since(&kept, 9).map(|c| c.len()), Some(MOST));
    }
}
