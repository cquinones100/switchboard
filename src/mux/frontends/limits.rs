//! What each kind of frontend may see and do, which `Welcome` tells it and
//! every message is held to again, since a setting may have changed since.
//!
//! A terminal and the macOS app are on the computer and get everything. The
//! phone gets what its app shows and does (src/phone) and no more: the
//! tabs running Claude and nothing of the other panes, mission control's
//! views it lists and their options that need nothing of the computer's
//! screen while Settings' `phone_views` is on, a tab's PR and ticket while
//! `phone_tab_views` is, its note while `phone_tab_note` is, and a Claude
//! started only in a place `remote::places` lists.

use serde::{Deserialize, Serialize};
use switchboard_protocol::ViewId;
use switchboard_protocol::action::names;
use switchboard_protocol::frontend::Frontend;
use switchboard_protocol::server::Welcome;
use switchboard_protocol::state::{Part as Followed, PartKind};

use super::{Frontends, options};
use crate::mission::views;
use crate::mux::PaneId;
use crate::mux::server::Server;
use crate::settings::{self, Key};

/// Who a part is worked out for: the frontends that may see the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum Audience {
    /// A terminal's and the macOS app's.
    Full,
    Phone,
}

impl Audience {
    pub fn of(frontend: Frontend) -> Audience {
        match frontend {
            Frontend::Phone => Audience::Phone,
            Frontend::Terminal | Frontend::Mac => Audience::Full,
        }
    }

    /// Who did something, as the server's log names it after "from your".
    pub fn name(self) -> &'static str {
        match self {
            Audience::Full => "frontend",
            Audience::Phone => "phone",
        }
    }
}

const EVERY_PART: [PartKind; 14] = [
    PartKind::Tabs,
    PartKind::Panes,
    PartKind::Prompts,
    PartKind::Grid,
    PartKind::Conversation,
    PartKind::Prs,
    PartKind::Tickets,
    PartKind::Notes,
    PartKind::Views,
    PartKind::Notifications,
    PartKind::Settings,
    PartKind::Actions,
    PartKind::Jobs,
    PartKind::Restart,
];

/// The phone's, beside a Claude pane's screen while Settings' `phone_screen`
/// is on: its notifications are mission control's view of them and what is
/// pushed to it.
const PHONES_PARTS: [PartKind; 9] = [
    PartKind::Tabs,
    PartKind::Panes,
    PartKind::Prompts,
    PartKind::Conversation,
    PartKind::Prs,
    PartKind::Tickets,
    PartKind::Notes,
    PartKind::Views,
    PartKind::Actions,
];

/// What the phone app does to a tab, its Claude, its PR and its ticket, and
/// the Autopilot view's Pause and Resume. The options of mission control's
/// menus are `options`' to name, and pairing is allowed beside them.
pub(super) const PHONES_ACTIONS: [&str; 14] = [
    names::ANSWER,
    names::STEP,
    names::MESSAGE,
    names::STOP,
    names::MARK_SEEN,
    names::REMIND,
    names::CLEAR_REMINDER,
    names::FLAG,
    names::UNFLAG,
    names::CLOSE_TAB,
    names::NEW_CLAUDE,
    names::READ_AGAIN,
    names::PAUSE_AUTOPILOT,
    names::RESUME_AUTOPILOT,
];

fn kind_of(part: &Followed) -> PartKind {
    match part {
        Followed::Tabs => PartKind::Tabs,
        Followed::Panes => PartKind::Panes,
        Followed::Prompts => PartKind::Prompts,
        Followed::Grid { .. } => PartKind::Grid,
        Followed::Conversation { .. } => PartKind::Conversation,
        Followed::Prs => PartKind::Prs,
        Followed::Tickets => PartKind::Tickets,
        Followed::Notes => PartKind::Notes,
        Followed::Views => PartKind::Views,
        Followed::Notifications => PartKind::Notifications,
        Followed::Settings => PartKind::Settings,
        Followed::Actions => PartKind::Actions,
        Followed::Jobs => PartKind::Jobs,
        Followed::Restart => PartKind::Restart,
    }
}

/// The parts an audience may follow.
fn parts_of(audience: Audience) -> Vec<PartKind> {
    let screens = settings::is_on(Key::PHONE_SCREEN).then_some(PartKind::Grid);
    match audience {
        Audience::Full => EVERY_PART.to_vec(),
        // Pairing a phone is a job, asked for before it is paired.
        Audience::Phone => {
            let others = [PartKind::Jobs].into_iter().chain(screens);
            PHONES_PARTS.into_iter().chain(others).collect()
        }
    }
}

/// Whether an audience is ever sent a part; one it may not see now comes
/// once it may.
pub(super) fn is_sent(audience: Audience, part: &Followed) -> bool {
    parts_of(audience).contains(&kind_of(part))
}

/// Whether an audience is let in at all, or why not: the phone while the
/// phone app is on.
pub(super) fn turned_off(audience: Audience) -> Result<(), String> {
    if audience == Audience::Phone && !settings::is_on(Key::PHONE) {
        return Err("The phone app is off.".into());
    }
    Ok(())
}

impl Server {
    pub(super) fn frontend_welcome(&mut self, audience: Audience) -> Welcome {
        let is_phone = audience == Audience::Phone;
        Welcome {
            run: self.part::<Frontends>().run.clone(),
            parts: parts_of(audience),
            views: self.views_seen(audience),
            actions: self.actions_of(audience),
            options: options::names_for(audience),
            claude_panes_only: is_phone,
            listed_places_only: is_phone,
        }
    }

    fn views_seen(&mut self, audience: Audience) -> Vec<ViewId> {
        let keys: Vec<String> = match audience {
            Audience::Phone if !settings::is_on(Key::PHONE_VIEWS) => Vec::new(),
            Audience::Phone => {
                let shown = crate::remote::views::SHOWN.iter();
                shown.map(|id| id.key().to_string()).collect()
            }
            Audience::Full => {
                // Every one there is, whatever there is to show in it now.
                let own = crate::mission::mission_view::all().iter().map(|v| v.id());
                let plugins = self.part::<crate::usage::Usage>().plugin_views();
                let plugins = plugins.iter().map(|p| views::ViewId::plugin(&p.name));
                let mut all: Vec<views::ViewId> = own.chain(plugins).collect();
                all.sort_by_key(|id| {
                    let (group, at) = views::place_of(*id);
                    (group as u8, at)
                });
                all.into_iter().map(|id| id.key().to_string()).collect()
            }
        };
        keys.into_iter().map(ViewId).collect()
    }

    /// The actions an audience may run, by name.
    pub(super) fn actions_of(&self, audience: Audience) -> Vec<String> {
        let all = self.actions_part(audience).into_iter();
        all.map(|a| a.name).collect()
    }

    /// Whether an audience may follow a part, or why not.
    pub(super) fn may_follow(&self, audience: Audience, part: &Followed) -> Result<(), String> {
        turned_off(audience)?;
        if !is_sent(audience, part) {
            return Err("The phone isn't sent that.".into());
        }
        match part {
            Followed::Grid { pane } => {
                let pane = PaneId(pane.0);
                self.seen_pane(audience, pane)?;
                // From the pane's program rather than the sidebar's last
                // read, so a shell Claude has just left shows nothing.
                if audience == Audience::Phone && !self.runs_claude(pane) {
                    return Err("That pane's Claude has ended.".into());
                }
                Ok(())
            }
            Followed::Conversation { pane } => {
                self.seen_pane(audience, PaneId(pane.0))?;
                self.remote_runs_claude(PaneId(pane.0))
            }
            _ => Ok(()),
        }
    }

    pub(super) fn remote_runs_claude(&self, pane: PaneId) -> Result<(), String> {
        self.part::<crate::remote::serve::Remote>()
            .claude_pane(self, pane)
    }

    /// Whether a pane is there for an audience, or why not: for the phone,
    /// only one running Claude.
    pub(super) fn seen_pane(&self, audience: Audience, pane: PaneId) -> Result<(), String> {
        if !self.panes.contains_key(&pane) {
            return Err("That pane has closed.".into());
        }
        match audience {
            Audience::Full => Ok(()),
            Audience::Phone => self.remote_runs_claude(pane),
        }
    }
}
