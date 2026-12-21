//! Scrolling a pane back through its history without the keyboard: by the
//! wheel, and by a native client (src/mux/native).

use super::PaneId;
use super::server::{CopyMode, PaneSlot, Server};

/// Copy mode the wheel brought up ends once the view is back at the bottom,
/// whether the wheel or the scroll bar took it there; copy mode entered by
/// hand stays until `q`.
pub(super) fn leave_wheel_copy_at_bottom(slot: &mut PaneSlot) {
    if slot.copy.as_ref().is_some_and(|c| c.exit_at_bottom) && slot.pane.scrolled() == 0 {
        slot.copy = None;
        slot.pane.copy_end();
    }
}

impl Server {
    /// Scrolls a pane back by rows (forward when negative), as tmux.conf's
    /// wheel did: into copy mode, and out again at the bottom.
    pub(super) fn scroll_pane(&mut self, pane: PaneId, rows: i32) {
        let Some(slot) = self.panes.get_mut(&pane) else {
            return;
        };
        if rows > 0 && slot.copy.is_none() {
            slot.copy = Some(CopyMode {
                exit_at_bottom: true,
                search: None,
            });
        }
        slot.pane.scroll(rows);
        leave_wheel_copy_at_bottom(slot);
        let tab = slot.tab;
        self.dirty_tab(tab);
    }
}
