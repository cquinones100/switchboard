//! M-a's walk through what needs you, in the sidebar's order: the tabs under
//! Needs you (reminders come due first, then waiting, then done), then
//! those under Flagged, then those under Build failing (`walk_build_failing` setting), then
//! those under Reminders elsewhere (a filtered sidebar's), then the
//! notifications while there are any (`needs_notices` setting);
//! and M-A's through the tabs under Idle (`next_idle`).
//! What tmux/agent-state.sh's `next` did with the list the sidebar daemon
//! wrote (`writeNeeds`), kept in `@agent_walk_window`, `@agent_walk_rest`,
//! `@agent_walk_after` and `@agent_notices_from`; here the same rules on the
//! sidebar's own list, with nothing that reads or acts, so each can be
//! tested on its own.
//!
//! Each press goes to the stop after this one, wrapping at the end, so
//! pressing it again and again walks the whole list; a tab stays waiting
//! after a visit until you answer it, so "the most urgent tab" would keep
//! coming back to the same one. A done tab leaves the list once seen, so
//! pressed again from it, the walk carries on with the stops that were after
//! it (`rest`). From a tab that only finished, is flagged or whose build
//! fails, or one not in the list, a reminder come due or a tab waiting on
//! you comes first, before the next finished one; the
//! next press from there picks up where the finished ones were left
//! (`after`), so the walk still reaches every one. Needs you is finished
//! before Build failing and the notifications: a tab that finished since the
//! last press, so isn't among the stops noted then, comes before them.

use crate::mux::TabId;

/// A place the walk can go: a tab, or the notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Tab(TabId),
    Notices,
}

/// Why a stop needs you, which says whether it comes first from a finished
/// tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Reminder,
    Waiting,
    Done,
    /// Flagged (M-f): after Needs you, so never first as a waiting tab is.
    Flagged,
    BuildFailing,
    /// Another repository's reminder come due, in a filtered sidebar:
    /// after the filtered repository's own, so never first as its are.
    ReminderElsewhere,
    Notices,
}

impl Why {
    /// A reminder come due, or waiting on you: before the next finished
    /// tab.
    fn urgent(self) -> bool {
        matches!(self, Why::Reminder | Why::Waiting)
    }
}

/// One stop on the walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stop {
    pub place: Place,
    pub why: Why,
}

/// Where the walk got to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Walk {
    /// The place it last went to.
    window: Option<Place>,
    /// The stops that were after it then.
    rest: Vec<Place>,
    /// Where the finished ones were left when it went to an urgent one.
    after: Option<Place>,
    /// The tab the notifications were last opened from, which counts as
    /// being at them while you are still there.
    notices_from: Option<TabId>,
    /// The finished tabs it went to since it last reached Build failing or
    /// the notifications.
    visited: Vec<Place>,
}

/// What a press of M-a comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Nothing needs you.
    Nothing,
    /// Only the tab you are at does.
    OnlyHere,
    /// Go to this stop (its place in the list).
    Go(usize),
}

impl Walk {
    /// The stop to go to from the tab `here`, keeping where the walk got to.
    pub fn next(&mut self, stops: &[Stop], here: TabId) -> Next {
        // A visited finished tab that left the list since (prompted again)
        // counts as new when it finishes, whatever this press comes to.
        self.visited
            .retain(|p| stops.iter().any(|s| s.place == *p && s.why == Why::Done));
        let n = stops.len();
        if n == 0 {
            return Next::Nothing;
        }
        let window_here = here;
        // At the notifications, while still in the tab they were opened from.
        let here = if self.window == Some(Place::Notices) && self.notices_from == Some(here) {
            Place::Notices
        } else {
            Place::Tab(here)
        };
        let walked_here = self.window == Some(here);
        let find = |place: Place| stops.iter().position(|s| s.place == place);
        let at = stops.iter().rposition(|s| s.place == here);
        let urgent = (0..n).find(|&i| Some(i) != at && stops[i].why.urgent());
        // Where the finished ones were left, kept whether or not the urgent
        // one is still listed (answered, it leaves).
        let after = self
            .after
            .take()
            .filter(|_| walked_here)
            .and_then(find)
            .filter(|&i| Some(i) != at);
        // Where the walk would go on from a stop that left the list (seen,
        // it clears): the first of the rest it noted still listed.
        let rest = if at.is_none() && walked_here {
            self.rest.iter().find_map(|p| find(*p))
        } else {
            None
        };
        let from_finished = at.is_none_or(|i| {
            matches!(
                stops[i].why,
                Why::Done
                    | Why::Flagged
                    | Why::BuildFailing
                    | Why::ReminderElsewhere
                    | Why::Notices
            )
        });
        let to = match urgent {
            Some(u) if from_finished => {
                // Where the walk was going before it turned aside to a
                // finished tab (below) comes before the stop after it.
                if let Some(i) = after {
                    self.after = Some(stops[i].place);
                } else if let Some(i) = at {
                    self.after = Some(stops[(i + 1) % n].place);
                } else if let Some(i) = rest.filter(|&i| i != u) {
                    self.after = Some(stops[i].place);
                }
                u
            }
            _ => {
                if let Some(i) = after {
                    i
                } else if let Some(i) = at {
                    // The notifications alone open again whatever was last
                    // done with them.
                    if n == 1 && stops[0].place != Place::Notices {
                        return Next::OnlyHere;
                    }
                    (i + 1) % n
                } else {
                    rest.unwrap_or(0)
                }
            }
        };
        // Needs you is finished before Flagged, Build failing and the
        // notifications:
        // about to go to one of those (on from one, from a stop that left
        // the list, or back from a detour to an urgent one), a tab that
        // finished since the last press (not in `rest` or `after`) comes
        // first, and the walk picks up where it was going after it. One the
        // walk went to this time round is passed over, since with
        // done_clears at "prompt" it stays listed once seen (`visited`).
        let unvisited_done = (0..n).find(|&i| {
            Some(i) != at && stops[i].why == Why::Done && !self.visited.contains(&stops[i].place)
        });
        let to = match unvisited_done {
            Some(done)
                if matches!(
                    stops[to].why,
                    Why::Flagged | Why::BuildFailing | Why::ReminderElsewhere | Why::Notices
                ) =>
            {
                self.after = Some(stops[to].place);
                done
            }
            _ => to,
        };
        match stops[to].why {
            Why::BuildFailing | Why::ReminderElsewhere | Why::Notices => self.visited.clear(),
            Why::Done => self.visited.push(stops[to].place),
            _ => {}
        }
        self.window = Some(stops[to].place);
        self.rest = stops[to + 1..].iter().map(|s| s.place).collect();
        if stops[to].place == Place::Notices {
            self.notices_from = Some(window_here);
        }
        Next::Go(to)
    }
}

/// M-A's walk through the idle tabs, in the sidebar's order (agent-state.sh's
/// `idle-next`): the tab after `here`, wrapping at the end, or the first
/// from a tab not among them. Nothing is kept between presses: an idle tab
/// stays idle when visited, so the next press from it goes on to the next.
pub fn next_idle(idle: &[TabId], here: TabId) -> Next {
    let n = idle.len();
    match idle.iter().position(|t| *t == here) {
        _ if n == 0 => Next::Nothing,
        Some(_) if n == 1 => Next::OnlyHere,
        Some(at) => Next::Go((at + 1) % n),
        None => Next::Go(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_idle_walk_goes_to_the_next_wrapping_and_from_elsewhere_to_the_first() {
        let idle = [TabId(4), TabId(2), TabId(9)];
        assert_eq!(next_idle(&idle, TabId(4)), Next::Go(1));
        assert_eq!(next_idle(&idle, TabId(9)), Next::Go(0), "wrapping");
        assert_eq!(next_idle(&idle, TabId(7)), Next::Go(0), "from a busy tab");
        assert_eq!(next_idle(&[TabId(4)], TabId(4)), Next::OnlyHere);
        assert_eq!(next_idle(&[TabId(4)], TabId(1)), Next::Go(0));
        assert_eq!(next_idle(&[], TabId(1)), Next::Nothing);
    }

    fn tab(n: u32, why: Why) -> Stop {
        Stop {
            place: Place::Tab(TabId(n)),
            why,
        }
    }

    const NOTICES: Stop = Stop {
        place: Place::Notices,
        why: Why::Notices,
    };

    /// Presses M-a from `from`, giving where it went.
    fn press(walk: &mut Walk, stops: &[Stop], from: u32) -> Option<Place> {
        match walk.next(stops, TabId(from)) {
            Next::Go(i) => Some(stops[i].place),
            _ => None,
        }
    }

    fn at(n: u32) -> Option<Place> {
        Some(Place::Tab(TabId(n)))
    }

    #[test]
    fn from_a_finished_tab_a_waiting_one_comes_before_the_next_finished() {
        let (done_a, done_b, waiting, done_c) = (1, 2, 3, 4);
        let mut w = Walk::default();
        let stops = [
            tab(waiting, Why::Waiting),
            tab(done_a, Why::Done),
            tab(done_b, Why::Done),
        ];
        assert_eq!(press(&mut w, &stops, done_a), at(waiting));
        assert_eq!(
            press(&mut w, &stops, waiting),
            at(done_b),
            "on after the one it left"
        );
        assert_eq!(press(&mut w, &stops, done_b), at(waiting));
        assert_eq!(press(&mut w, &stops, waiting), at(done_a), "and round");

        // Answered, the waiting tab leaves: the walk picks up after the
        // finished one it left.
        assert_eq!(press(&mut w, &stops, done_a), at(waiting));
        let answered = [tab(done_a, Why::Done), tab(done_b, Why::Done)];
        assert_eq!(press(&mut w, &answered, waiting), at(done_b));

        // A finished tab that clears once seen, mid-walk: the detour to a
        // waiting tab goes on from the rest of the walk after it.
        let three = [
            tab(done_a, Why::Done),
            tab(done_b, Why::Done),
            tab(done_c, Why::Done),
        ];
        assert_eq!(press(&mut w, &three, done_a), at(done_b));
        let seen = [
            tab(waiting, Why::Waiting),
            tab(done_a, Why::Done),
            tab(done_c, Why::Done),
        ];
        assert_eq!(press(&mut w, &seen, done_b), at(waiting));
        assert_eq!(
            press(&mut w, &seen, waiting),
            at(done_c),
            "not back to done_a"
        );
    }

    #[test]
    fn the_notifications_come_last_and_the_walk_goes_round_from_them() {
        let (done_a, done_b, waiting) = (1, 2, 3);
        let mut w = Walk::default();
        let stops = [tab(done_a, Why::Done), NOTICES];
        w.window = Some(Place::Tab(TabId(done_a)));
        assert_eq!(
            press(&mut w, &stops, done_a),
            Some(Place::Notices),
            "from the last finished tab, the notifications"
        );
        let with_waiting = [tab(waiting, Why::Waiting), NOTICES];
        assert_eq!(press(&mut w, &with_waiting, done_b), at(waiting));

        // Opened in the same tab's sidebar, the next press from there goes
        // on round, not to them again.
        let mut w = Walk::default();
        let stops = [tab(done_a, Why::Done), tab(done_b, Why::Done), NOTICES];
        assert_eq!(press(&mut w, &stops, 9), at(done_a));
        assert_eq!(press(&mut w, &stops, done_a), at(done_b));
        assert_eq!(press(&mut w, &stops, done_b), Some(Place::Notices));
        assert_eq!(press(&mut w, &stops, done_b), at(done_a));

        // The notifications all that needs you: every press opens them.
        let alone = [NOTICES];
        assert_eq!(press(&mut w, &alone, done_b), Some(Place::Notices));
        assert_eq!(press(&mut w, &alone, done_b), Some(Place::Notices));
    }

    #[test]
    fn nothing_or_only_this_tab_goes_nowhere() {
        let mut w = Walk::default();
        assert_eq!(w.next(&[], TabId(1)), Next::Nothing);
        assert_eq!(w.next(&[tab(1, Why::Waiting)], TabId(1)), Next::OnlyHere);
        assert_eq!(w.next(&[tab(1, Why::Waiting)], TabId(2)), Next::Go(0));
        // Flagged tabs follow Needs you, as their group does.
        let stops = [
            tab(6, Why::Waiting),
            tab(7, Why::Done),
            tab(5, Why::Flagged),
        ];
        let mut w = Walk::default();
        assert_eq!(press(&mut w, &stops, 1), at(6));
        assert_eq!(press(&mut w, &stops, 6), at(7));
        // A tab still waiting on you comes back first, then the walk goes
        // on to the flagged one.
        assert_eq!(press(&mut w, &stops, 7), at(6));
        assert_eq!(press(&mut w, &stops, 6), at(5));
        // From a flagged tab, a tab waiting on you since comes first.
        let stops = [
            tab(8, Why::Waiting),
            tab(7, Why::Done),
            tab(5, Why::Flagged),
        ];
        assert_eq!(press(&mut w, &stops, 5), at(8));
    }

    // Another repository's reminder come due is walked after Needs you and
    // Build failing, never first as the filtered repository's own is.
    #[test]
    fn reminders_elsewhere_come_after_needs_you_and_build_failing() {
        let (done, failing, elsewhere) = (2, 3, 4);
        let stops = [
            tab(done, Why::Done),
            tab(failing, Why::BuildFailing),
            tab(elsewhere, Why::ReminderElsewhere),
        ];
        let mut w = Walk::default();
        assert_eq!(press(&mut w, &stops, 9), at(done));
        // Seen, the finished tab leaves the list.
        let stops = [
            tab(failing, Why::BuildFailing),
            tab(elsewhere, Why::ReminderElsewhere),
        ];
        assert_eq!(press(&mut w, &stops, done), at(failing));
        assert_eq!(press(&mut w, &stops, failing), at(elsewhere));
        assert_eq!(press(&mut w, &stops, elsewhere), at(failing));

        // A tab that finished since comes before it.
        let stops = [
            tab(done, Why::Done),
            tab(failing, Why::BuildFailing),
            tab(elsewhere, Why::ReminderElsewhere),
        ];
        assert_eq!(press(&mut w, &stops, failing), at(done));
    }

    #[test]
    fn build_failing_tabs_come_after_those_that_need_you_and_stay_on_the_walk() {
        let (waiting, failing_a, failing_b) = (1, 2, 3);
        let stops = [
            tab(waiting, Why::Waiting),
            tab(failing_a, Why::BuildFailing),
            tab(failing_b, Why::BuildFailing),
        ];
        let mut w = Walk::default();
        assert_eq!(press(&mut w, &stops, 9), at(waiting));
        assert_eq!(press(&mut w, &stops, waiting), at(failing_a));
        // From a failing tab, one waiting on you comes first, then the walk
        // picks up after the failing one it left.
        assert_eq!(press(&mut w, &stops, failing_a), at(waiting));
        assert_eq!(press(&mut w, &stops, waiting), at(failing_b));
        // A lone failing tab is the only one that needs you.
        let alone = [tab(failing_a, Why::BuildFailing)];
        assert_eq!(w.next(&alone, TabId(failing_a)), Next::OnlyHere);
        assert_eq!(w.next(&alone, TabId(waiting)), Next::Go(0));
    }

    #[test]
    fn a_tab_that_finished_since_the_last_press_comes_before_build_failing() {
        let (done_a, failing_b, done_c, failing_d, waiting) = (1, 2, 3, 4, 5);
        let mut w = Walk::default();
        let stops = [tab(done_a, Why::Done), tab(failing_b, Why::BuildFailing)];
        assert_eq!(press(&mut w, &stops, 9), at(done_a));
        // done_a is seen and leaves; done_c finishes meanwhile.
        let since = [tab(done_c, Why::Done), tab(failing_b, Why::BuildFailing)];
        assert_eq!(press(&mut w, &since, done_a), at(done_c));
        let seen = [tab(failing_b, Why::BuildFailing)];
        assert_eq!(press(&mut w, &seen, done_c), at(failing_b));

        // From a failing tab, one that finished meanwhile comes before the
        // next failing one, and the walk then goes on to it.
        let failing = [
            tab(failing_b, Why::BuildFailing),
            tab(failing_d, Why::BuildFailing),
        ];
        let mut w = Walk::default();
        assert_eq!(press(&mut w, &failing, 9), at(failing_b));
        assert_eq!(press(&mut w, &failing, failing_b), at(failing_d));
        assert_eq!(
            press(&mut w, &failing, failing_d),
            at(failing_b),
            "wrapping"
        );
        let finished = [
            tab(done_c, Why::Done),
            tab(failing_b, Why::BuildFailing),
            tab(failing_d, Why::BuildFailing),
        ];
        assert_eq!(press(&mut w, &finished, failing_b), at(done_c));
        assert_eq!(press(&mut w, &failing, done_c), at(failing_d));

        // A tab waiting on you still comes first from a failing one.
        let both = [
            tab(waiting, Why::Waiting),
            tab(done_c, Why::Done),
            tab(failing_b, Why::BuildFailing),
        ];
        assert_eq!(press(&mut w, &both, failing_d), at(waiting));

        // Back from that detour, with the tab still waiting, the finished
        // one comes before the failing one the walk was going on to.
        assert_eq!(press(&mut w, &both, waiting), at(done_c));
        assert_eq!(press(&mut w, &failing, done_c), at(failing_b));
    }

    #[test]
    fn a_finished_tab_that_stays_listed_once_seen_doesnt_hold_the_walk() {
        // done_clears at "prompt": the finished mark stays after a visit.
        let (waiting, done, failing_b, failing_c) = (1, 2, 3, 4);
        let stops = [
            tab(waiting, Why::Waiting),
            tab(done, Why::Done),
            tab(failing_b, Why::BuildFailing),
            tab(failing_c, Why::BuildFailing),
        ];
        let mut w = Walk::default();
        let mut from = failing_b;
        w.window = at(from);
        let mut reached = Vec::new();
        for _ in 0..8 {
            let to = press(&mut w, &stops, from);
            reached.push(to);
            let Some(Place::Tab(TabId(t))) = to else {
                panic!("went nowhere")
            };
            from = t;
        }
        assert!(reached.contains(&at(failing_c)), "{reached:?}");
        assert!(reached.contains(&at(failing_b)), "{reached:?}");
        assert!(reached.contains(&at(done)), "{reached:?}");

        // Two that finished meanwhile are both visited before the failing
        // one the walk was going on to.
        let (done_a, done_b) = (5, 6);
        let failing = [
            tab(failing_b, Why::BuildFailing),
            tab(failing_c, Why::BuildFailing),
        ];
        let mut w = Walk::default();
        assert_eq!(press(&mut w, &failing, 9), at(failing_b));
        let finished = [
            tab(done_a, Why::Done),
            tab(done_b, Why::Done),
            tab(failing_b, Why::BuildFailing),
            tab(failing_c, Why::BuildFailing),
        ];
        assert_eq!(press(&mut w, &finished, failing_b), at(done_a));
        assert_eq!(press(&mut w, &finished, done_a), at(done_b));
        assert_eq!(press(&mut w, &finished, done_b), at(failing_c));

        // A visited finished tab prompted again and finishing anew, while
        // the walk is away at a waiting tab, is visited again.
        let mut w = Walk::default();
        let first = [tab(done_a, Why::Done), tab(failing_b, Why::BuildFailing)];
        assert_eq!(press(&mut w, &first, 9), at(done_a));
        let prompted = [
            tab(waiting, Why::Waiting),
            tab(failing_b, Why::BuildFailing),
        ];
        assert_eq!(press(&mut w, &prompted, done_a), at(waiting));
        let again = [
            tab(waiting, Why::Waiting),
            tab(done_a, Why::Done),
            tab(failing_b, Why::BuildFailing),
        ];
        assert_eq!(press(&mut w, &again, waiting), at(done_a));
    }
}
