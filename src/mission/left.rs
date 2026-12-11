//! What a mission control view was left with (`trail::Left`): read from
//! the view on the screen as it is drawn, for its place on the session's
//! trail to carry, and put back when M-Tab, M-{ or M-} go to that place,
//! so a view comes back as it was left rather than fresh, as it opens by
//! name.

use super::{Focus, Mission, Pane};
use crate::mux::trail::Left;

impl Mission {
    /// What the view on the screen has now, for its place on the trail to
    /// bring back (`trail::Left`); none for a picker, several views at once
    /// or a walk of the list of views not yet rested.
    pub fn left_with(&self) -> Option<Left> {
        if self.picker || self.grid.is_some() || self.nav_held.is_some() {
            return None;
        }
        let item = self.chosen_id();
        let side_top = match (&self.side, self.side_key()) {
            (Some((view, id, top)), Some(key)) if *view == self.view && *id == key => Some(*top),
            _ => None,
        };
        Some(Left {
            item,
            occurrence: self.chosen_item().and_then(super::history::occurrence_of),
            check: self
                .chosen_check()
                .and_then(|_| self.ci_check.as_ref())
                .map(|(_, key)| key.clone()),
            // The pane given the keys in this view, rather than `pane_now`,
            // which waits on a draw that shows it.
            pane: self
                .pane
                .filter(|(view, _)| *view == self.view)
                .map_or(Pane::List, |(_, pane)| pane),
            side_top,
            filter: self
                .filter
                .as_ref()
                .map(|f| f.typed().to_string())
                .filter(|t| !t.is_empty()),
        })
    }

    /// Takes up what a view was left with (`left_with`), the view already
    /// in front and put together with `left`'s filter: the cursor on the
    /// same item wherever it now sits, the same pane holding the keys, and
    /// the pane beside at the same scroll. False, changing nothing, when
    /// the item is no longer listed.
    pub fn take_up_left(&mut self, left: &Left) -> bool {
        let Some(id) = left.item.as_deref() else {
            return true;
        };
        // A notification kept more than once under one id: the same
        // occurrence of it.
        let occurrence = left.occurrence.and_then(|at| {
            self.current()?
                .data
                .items
                .iter()
                .position(|i| i.id == id && super::history::occurrence_of(i) == Some(at))
        });
        let Some(at) = occurrence
            .map(|i| i as isize)
            .or_else(|| self.place_of_id(id))
        else {
            return false;
        };
        self.cursor = at;
        self.at_top = false;
        self.ci_check = left.check.clone().map(|key| (id.to_string(), key));
        if let (Some(top), Some(key)) = (left.side_top, self.side_key()) {
            self.side = Some((self.view, key, top));
        }
        if left.pane != Pane::List {
            self.pane = Some((self.view, left.pane));
            self.focus = Some(Focus::Item);
        }
        true
    }
}
