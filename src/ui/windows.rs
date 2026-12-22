//! The two windows a native client shows (the macOS app): the workspace's,
//! and mission control's while it is open, each with overlays of its own and
//! each usable while the other stands. A terminal has the workspace's alone,
//! mission control one more overlay in it.
//!
//! `Stack::layers` is always the overlays of the window that has the keys, so
//! whatever takes a key, opens a box or asks what is on top goes by that
//! window without naming one; the other window's wait in `Stack::behind`
//! (`Stack::bring` swaps them). What belongs to the workspace's window
//! whichever has the keys (the pictures beside a pane) asks for `main`.

use crate::mux::part::CtxExt;
use crate::mux::server::{ClientId, Server};
use serde::{Deserialize, Serialize};

use super::{Layer, Message, Stack};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Window {
    #[default]
    Main,
    Mission,
}

impl Stack {
    /// The window that has the keys.
    pub fn front(&self) -> Window {
        self.front
    }

    /// Gives a window the keys, and with them the next box opened.
    pub(crate) fn bring(&mut self, window: Window) {
        if self.front != window {
            std::mem::swap(&mut self.layers, &mut self.behind);
            self.front = window;
        }
    }

    /// Ends mission control's window once mission control has closed: a box
    /// it left open is the workspace's, which has the keys again.
    pub(crate) fn settle(&mut self) {
        let open = |layers: &[Layer]| layers.iter().any(|l| l.overlay.kind() == "mission");
        let windowed = self.front == Window::Mission || !self.behind.is_empty();
        if windowed && !open(self.of(Window::Mission)) {
            self.bring(Window::Main);
            let left = std::mem::take(&mut self.behind);
            self.layers.extend(left);
        }
    }

    /// Whether mission control is open in a window of its own.
    pub fn mission_apart(&self) -> bool {
        self.front == Window::Mission || !self.behind.is_empty()
    }

    /// A window's overlays, bottom first.
    pub(crate) fn of(&self, window: Window) -> &[Layer] {
        if window == self.front {
            &self.layers
        } else {
            &self.behind
        }
    }

    pub(crate) fn of_mut(&mut self, window: Window) -> &mut Vec<Layer> {
        if window == self.front {
            &mut self.layers
        } else {
            &mut self.behind
        }
    }

    /// The workspace's own window's overlays.
    pub(crate) fn main(&self) -> &[Layer] {
        self.of(Window::Main)
    }

    /// Both windows' overlays.
    pub(crate) fn every(&self) -> impl Iterator<Item = &Layer> {
        self.layers.iter().chain(&self.behind)
    }

    pub(crate) fn every_mut(&mut self) -> impl Iterator<Item = &mut Layer> {
        self.layers.iter_mut().chain(&mut self.behind)
    }

    /// Mission control, while the window that has the keys shows it.
    pub fn mission(&self) -> Option<&crate::mission::Mission> {
        let mut own = self.layers.iter();
        own.find_map(|l| l.overlay.as_ref().as_any().downcast_ref())
    }

    /// Mission control in the workspace's own window, a terminal's.
    pub fn main_mission(&self) -> Option<&crate::mission::Mission> {
        let mut own = self.main().iter();
        own.find_map(|l| l.overlay.as_ref().as_any().downcast_ref())
    }

    /// Takes the overlays `which` picks out of both windows.
    pub(crate) fn take(&mut self, mut which: impl FnMut(&Layer) -> bool) -> Vec<Layer> {
        let mut taken: Vec<Layer> = self.layers.extract_if(.., |l| which(l)).collect();
        taken.extend(self.behind.extract_if(.., |l| which(l)));
        taken
    }
}

impl Server {
    /// `close_overlays`, in the window that has the keys alone: a message
    /// there never takes the place of one in the other, which may be a wait.
    pub(crate) fn close_own(&mut self, client: ClientId, kind: &str) {
        let Some(c) = self.clients.get(&client) else {
            return;
        };
        let own = c.overlays.layers.iter();
        let own: Vec<u64> = own
            .filter(|l| l.overlay.kind() == kind)
            .map(|l| l.id)
            .collect();
        self.close_layers(client, |l| own.contains(&l.id));
    }

    /// What a client's message says while it is up, in the window that has
    /// the keys.
    pub fn message_shown(&self, client: ClientId) -> Option<String> {
        let c = self.clients.get(&client)?;
        let mut own = c.overlays.layers.iter().rev();
        own.find_map(|l| l.overlay.as_ref().as_any().downcast_ref::<Message>())
            .map(|m| m.text().to_string())
    }

    /// Closes a client's message, in the window that has the keys.
    pub fn unsay(&mut self, client: ClientId) {
        self.close_own(client, "message");
    }

    /// `say`, in the window of the client that asked, whichever is in front.
    pub(crate) fn say_in(&mut self, client: Option<ClientId>, window: Option<Window>, text: &str) {
        match client {
            Some(id) => self.in_window(id, window, |server| server.say(client, text)),
            None => self.say(None, text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Overlay;

    fn layer(overlay: impl Overlay) -> Layer {
        Layer::new(Box::new(overlay))
    }

    #[test]
    fn each_window_keeps_its_own_boxes_and_a_box_left_by_mission_control_goes_to_the_other() {
        let mut stack = Stack::default();
        stack
            .layers
            .push(layer(Message::new("in the workspace", 5)));
        stack.bring(Window::Mission);
        assert!(stack.is_empty() && stack.mission_apart());
        stack.layers.push(layer(crate::mission::Mission::new()));
        stack
            .layers
            .push(layer(Message::new("over mission control", 5)));
        stack.settle();
        assert_eq!(stack.kinds(), ["mission", "message"]);
        assert_eq!(stack.main().len(), 1);
        stack.bring(Window::Main);
        assert_eq!(stack.kinds(), ["message"]);
        assert!(stack.find::<crate::mission::Mission>().is_some());
        assert_eq!(stack.take(|l| l.overlay.kind() == "mission").len(), 1);
        stack.settle();
        assert_eq!(stack.kinds(), ["message", "message"]);
        assert!(!stack.mission_apart());
    }
}
