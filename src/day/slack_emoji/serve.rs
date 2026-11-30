//! A workspace's emoji on the server: what was loaded of each name, and one
//! load off the task for the names a draw wants that aren't held, so the
//! Slack view asks `SlackEmojis::slack_emoji` as it draws and gets each picture
//! once it is there, every client drawn again as they arrive. A name held is
//! loaded again once `KEEP` runs out; a load that failed is tried again
//! after `RETRY_MS`, not on every draw.

use std::collections::{HashMap, HashSet};

use super::{Custom, Store};
use crate::mux::part::{Ctx, Part};
use crate::mux::server::Event;
use crate::util;

/// How long after a failed load a name is asked for again.
const RETRY_MS: i64 = 15 * 60 * 1000;

#[derive(Default)]
pub struct SlackEmojis {
    /// Each name loaded, and when it is due to be loaded again.
    held: HashMap<String, (Custom, i64)>,
    /// When a load of a name not held failed, for its retry.
    failed: HashMap<String, i64>,
    /// The names being loaded now.
    loading: HashSet<String>,
    /// The workspace what is held came from: one signed in to since lets
    /// all of it go.
    team: String,
    /// When the sign-in was last read for its workspace.
    team_read_at: i64,
}

/// How often the sign-in's workspace is read again, a small file.
const TEAM_EVERY_MS: i64 = 5_000;

#[derive(Debug)]
pub enum SlackEmojisEvent {
    /// The workspace looked in, what was found of the names asked, and the
    /// names asked.
    Loaded(String, Vec<(String, Custom)>, Vec<String>),
    Failed(Vec<String>),
}

impl Part for SlackEmojis {
    fn name(&self) -> &'static str {
        "Slack emoji"
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<SlackEmojisEvent>() {
            self.event(ctx, *event);
        }
    }
}

impl SlackEmojis {
    /// What each of `names` is, of those loaded (a name whose load failed
    /// as `Unknown`), the rest loaded off the task; nothing while Settings'
    /// `slack_emoji` is off.
    pub fn slack_emoji(
        &mut self,
        ctx: &mut dyn Ctx,
        names: impl IntoIterator<Item = String>,
    ) -> HashMap<String, Custom> {
        let mut out = HashMap::new();
        if !super::on() {
            return out;
        }
        let now = util::now_ms();
        if now - self.team_read_at >= TEAM_EVERY_MS {
            self.team_read_at = now;
            self.team_from(super::signed_in_team().unwrap_or_default());
        }
        let mut wanted = Vec::new();
        for name in names {
            if out.contains_key(&name) || wanted.contains(&name) {
                continue;
            }
            let due = match self.held.get(&name) {
                Some((custom, due)) => {
                    out.insert(name.clone(), custom.clone());
                    *due <= now
                }
                None => match self.failed.get(&name) {
                    // A name that couldn't be looked up (no sign-in, the
                    // scope missing, Slack out of reach) is drawn as its code
                    // until a retry finds it, never as a cut placeholder.
                    Some(at) => {
                        out.insert(name.clone(), Custom::Unknown);
                        now - at >= RETRY_MS
                    }
                    None => true,
                },
            };
            if due && !self.loading.contains(&name) {
                wanted.push(name);
            }
        }
        if wanted.is_empty() || tokio::runtime::Handle::try_current().is_err() {
            return out;
        }
        self.loading.extend(wanted.iter().cloned());
        let tx = ctx.queue();
        tokio::spawn(async move {
            let team = super::signed_in_team();
            let found = match &team {
                Some(team) => super::load(&Store::of(team), &wanted).await,
                None => Err("no Slack sign-in".to_string()),
            };
            let event = match found {
                Ok(found) => SlackEmojisEvent::Loaded(team.unwrap_or_default(), found, wanted),
                Err(_) => SlackEmojisEvent::Failed(wanted),
            };
            let _ = tx.send(Event::to::<SlackEmojis>(event));
        });
        out
    }

    /// Lets go of what is held when it came from another workspace than
    /// `team`, the one signed in to now (empty with none).
    fn team_from(&mut self, team: String) {
        if team != self.team {
            self.held.clear();
            self.failed.clear();
            self.loading.clear();
            self.team = team;
        }
    }

    fn event(&mut self, ctx: &mut dyn Ctx, event: SlackEmojisEvent) {
        let now = util::now_ms();
        let (found, asked) = match event {
            // A load from a workspace no longer signed in to is dropped.
            SlackEmojisEvent::Loaded(team, _, asked) if team != self.team => {
                for name in &asked {
                    self.loading.remove(name);
                }
                return;
            }
            SlackEmojisEvent::Loaded(_, found, asked) => (found, asked),
            SlackEmojisEvent::Failed(asked) => (Vec::new(), asked),
        };
        for name in &asked {
            self.loading.remove(name);
        }
        let mut changed = false;
        let found_names: HashSet<String> = found.iter().map(|(n, _)| n.clone()).collect();
        for (name, custom) in found {
            self.failed.remove(&name);
            // A name the workspace lacks is asked about again sooner, as
            // it may be a new emoji.
            let keep = match custom {
                Custom::Unknown => super::UNKNOWN_AGAIN,
                _ => super::KEEP,
            };
            let due = now + keep.as_millis() as i64;
            self.held.insert(name, (custom, due));
            changed = true;
        }
        // A failed name is now drawn as its code, so the board changes too.
        for name in asked.into_iter().filter(|n| !found_names.contains(n)) {
            changed = true;
            // One held (its cache emptied underneath) waits as one never
            // loaded does.
            if let Some((_, due)) = self.held.get_mut(&name) {
                *due = now + RETRY_MS;
            }
            self.failed.insert(name, now);
        }
        if changed {
            ctx.mission_changed();
            ctx.redraw_everywhere();
        }
    }
}
