//! The sidebar's cursor brought back to a row it lists, when the tab or
//! line it was on is no longer listed (a tab filtered out or left out for its
//! reminder, a group gone, the health light's mark once all is well).

use super::super::render::Owner;
use crate::mux::server::Server;
use crate::sidebar::Sidebar;

impl Server {
    /// The cursor back to the tab in front when it is on a tab or a line
    /// the sidebar no longer lists; on a tab of a folded group, onto that
    /// group's line.
    pub(super) fn sidebar_cursor_back(&mut self, session: &str) {
        let stops = self.sidebar_stops(session);
        // With every tab left out for its reminder, the cursor goes onto a
        // notification, or with none, the sidebar gives the focus back.
        // A search matching nothing isn't that: it keeps the focus.
        let searching = self
            .part::<Sidebar>()
            .sides
            .get(session)
            .is_some_and(|s| s.filter.is_some());
        if stops.is_empty() && !searching && self.part::<Sidebar>().focused(session) {
            let notices = self.sidebar_notice_stops(session);
            let cursor = self.part_mut::<Sidebar>().side(session).cursor.clone();
            let on_notice = cursor
                .as_ref()
                .is_some_and(|c| notices.iter().any(|n| n.same_row(c)));
            match notices.first() {
                _ if on_notice => {}
                Some(first) => {
                    self.part_mut::<Sidebar>().side(session).cursor = Some(first.clone())
                }
                None => self.sidebar_leave(session),
            }
            return;
        }
        // A tab a / search leaves out stays under the cursor; one the
        // repository filter or hidden reminders leave out does not.
        let searching = self
            .part::<Sidebar>()
            .sides
            .get(session)
            .and_then(|s| s.filter.as_ref())
            .is_some_and(|f| !f.typed().trim().is_empty());
        let filtered = self.sidebar_repo(session).is_some() || !searching;
        let cursor = self.part_mut::<Sidebar>().side(session).cursor.clone();
        let folded_over = cursor
            .as_ref()
            .and_then(Owner::tab)
            .and_then(|t| self.sidebar_group_of(session, t))
            .filter(|stage| self.sidebar_group_folded(session, *stage))
            .map(Owner::Group);
        if let Some(group) = folded_over {
            self.part_mut::<Sidebar>().side(session).cursor = Some(group);
            return;
        }
        let gone = match cursor.as_ref() {
            Some(Owner::Tab(t)) => filtered && !stops.contains(&Owner::Tab(*t)),
            Some(group @ Owner::Group(_)) => !stops.contains(group),
            Some(Owner::Health) => !self.sidebar_health_stop(session),
            // A notification the Notifications window kept, while they are
            // folded.
            Some(Owner::Notice { .. }) => self
                .part_mut::<Sidebar>()
                .sides
                .get(session)
                .is_some_and(|s| s.notices_folded),
            _ => false,
        };
        if !gone {
            return;
        }
        // The tab in front when the sidebar lists it, else its first stop.
        let here = self.session(session).map(|s| Owner::Tab(s.current));
        let back = here
            .clone()
            .filter(|h| stops.contains(h))
            .or_else(|| stops.first().cloned())
            .or(here);
        // Onto another tab than the one in front, it comes to the front, as
        // j and k bring one, so the cursor and the pane agree.
        let focused = self.part_mut::<Sidebar>().focused(session);
        let current = self.session(session).map(|s| s.current);
        self.part_mut::<Sidebar>().side(session).cursor = back.clone();
        if focused
            && let Some(Owner::Tab(t)) = back
            && Some(t) != current
        {
            self.select_tab(session, t);
        }
    }
}
