//! What M-p lists for the view in front, and one of them run: the names
//! the view offers on its socket (`follow::Offers`), each the second half
//! of one of the views' own commands (`pr-view-read-again`), run as the
//! view's key or menu would.

use super::{Act, Pager, board};

/// The names `offered` gives reading the view again and opening its page.
pub const OFFER_AGAIN: &str = "read-again";
pub const OFFER_OPEN: &str = "open";

impl Pager {
    /// What M-p lists for the view as it is now, by the names its
    /// commands have after the view's own (`pr-view-<name>`, the views'
    /// manifest): reading it again where r does, opening it where its menu
    /// or o does, and each workspace command its menu presses.
    pub fn offered(&self) -> Vec<String> {
        let mut names = Vec::new();
        if self.follows {
            names.push(OFFER_AGAIN.to_string());
        }
        let actions = self.menu_of().map_or(&[][..], |(_, actions)| actions);
        if self.page().is_some() || actions.iter().any(|(_, d)| matches!(d, board::Do::Open(_))) {
            names.push(OFFER_OPEN.to_string());
        }
        for (_, does) in actions {
            if let board::Do::Press(name) = does
                && !names.contains(name)
            {
                names.push(name.clone());
            }
        }
        names
    }

    /// The page `o` opens: the view's own (the link reader's), else the
    /// board's (a ticket's in Linear, an issue's on GitHub).
    pub(super) fn page(&self) -> Option<String> {
        self.url.clone().or_else(|| match &self.content {
            super::Content::Board(b) => b.page.clone(),
            _ => None,
        })
    }

    /// One of `offered` run as its key or its menu's entry would: `None`
    /// when the view offers it no longer.
    pub fn run_offered(&mut self, name: &str) -> Option<Act> {
        if !self.offered().iter().any(|n| n == name) {
            return None;
        }
        self.menu = None;
        let actions = self.menu_of().map_or(&[][..], |(_, actions)| actions);
        let open = actions.iter().find_map(|(_, d)| match d {
            board::Do::Open(url) => Some(url.clone()),
            _ => None,
        });
        Some(match name {
            OFFER_AGAIN => self.read_again(),
            OFFER_OPEN => Act::Open(open.or_else(|| self.page())?),
            press => Act::Press(press.to_string()),
        })
    }
}
