//! The options of mission control's menus, an item's and a view's, that need
//! nothing of the computer's screen (`views::kind_of`), and running one with no
//! client: what the phone app's `phone-item` and `phone-view` run
//! (src/phone/mission.rs) and the core protocol's frontends
//! (src/mux/frontends/options.rs). The menus are mission control's own
//! (`item_choices`, `notice_row_menu`, `view_acts::of`), built again when an
//! option is run, so one no longer offered is refused, and an option runs
//! through the same `mission_run` and `whole_run` mission control's do.
//! Whether a frontend may is asked where it asks, never here.

use std::time::Duration;

use serde_json::Value;
use tokio::sync::oneshot;

use super::serve::{Remote, RemoteEvent};
use super::views::{self, Kind};
use crate::items::Item;
use crate::mission::choices::{self, Do};
use crate::mission::view_acts;
use crate::mission::views::View;
use crate::mission::{Finish, Notice, NoticeLook, Ran, with_check};
use crate::mux::input::{Key, KeyCode, Mods};
use crate::mux::part::Ctx as _;
use crate::mux::server::{Answer, Opened, Reply, Server};
use crate::settings;
use crate::usage::serve::ViewKind;

/// The longest the Usage view the phone lists goes before it is worked
/// out again: its limits and spend move by the minute.
const USAGE_EVERY: Duration = Duration::from_secs(60);

/// What the server says when a tap names something that has gone.
pub(crate) const GONE: &str = "That has changed since the menu opened.";

/// What an option's work gave, as a command's answer.
fn ran_reply(done: Result<String, String>) -> Reply {
    match done {
        Ok(said) if said.trim().is_empty() => Reply::ok("Done."),
        Ok(said) => Reply::ok(said),
        Err(why) => Reply::fail(why),
    }
}

/// The server's own `Finish` for an option run with no client, handed back
/// to it with the reply once its work off the task is done.
pub struct Finished {
    pub finish: Finish,
    pub reply: oneshot::Sender<Answer>,
}

impl std::fmt::Debug for Finished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Finished")
    }
}

/// An option of a menu offered away from the computer's screen.
pub(crate) struct Offered {
    pub label: String,
    pub kind: Kind,
}

/// What an option of a view's own menu does: one of
/// mission control's `view_acts`, or the Autopilot view's Pause (`true`)
/// or Resume, run through `Autopilot::pause` as mission control's
/// and the Slack relay's are.
pub(crate) enum ViewOption {
    Whole(view_acts::Whole),
    Pause(bool),
}

impl Server {
    /// The views mission control shows that the phone lists, in the
    /// phone's order: `None` while Settings' `phone_views` is off. The
    /// Usage view is worked out off the task at most every `USAGE_EVERY`
    /// for the phone, which the phone app follows whether or not a phone
    /// has it open. Autopilot is kept while it is stopped, as mission
    /// control keeps it in front, so its card says it is off (board 200).
    pub(crate) fn views_away(&mut self) -> Option<Vec<View>> {
        if !settings::is_on(settings::Key::PHONE_VIEWS) {
            return None;
        }
        self.with(|p: &mut crate::usage::Usage, ctx| {
            p.keep_within(ctx, ViewKind::Usage, USAGE_EVERY)
        });
        let look = NoticeLook::every(views::SCREENFUL);
        let all = self.mission_views(false, &[crate::autopilot::mission_view::ID], &look);
        // A new note's notification carries its first line and its path:
        // kept in the history, it still reaches the phone only while
        // Settings' new_notes is on.
        let notes_shown = settings::is_on(settings::Key::NEW_NOTES);
        Some(
            views::SHOWN
                .iter()
                .filter_map(|id| all.iter().find(|v| v.id == *id).cloned())
                .map(|mut view| {
                    if !notes_shown {
                        view.data.items.retain(|item| !is_note_notice(item));
                    }
                    view
                })
                .collect(),
        )
    }

    /// The tab's Claude pane, for going to its channel.
    pub(crate) fn claude_panes_of_tabs(
        &self,
    ) -> impl Fn(crate::mux::TabId) -> Option<String> + use<> {
        let panes: Vec<(crate::mux::TabId, String)> = self
            .sidebar_all_tabs()
            .into_iter()
            .filter_map(|t| Some((t.id, t.claude_pane?.to_string())))
            .collect();
        move |tab| {
            panes
                .iter()
                .find(|(t, _)| *t == tab)
                .map(|(_, p)| p.clone())
        }
    }

    /// The item a menu is opened for: CI's on its first failed check, as
    /// mission control's opens on the one chosen.
    fn menu_item_away(view: &View, item: &Item) -> Item {
        if view.id == crate::mission::ci_view::ID {
            with_check(item.clone(), 0)
        } else {
            item.clone()
        }
    }

    /// What an item's menu offers away from mission control, `pane_of`
    /// giving the pane going to a tab goes to.
    pub(crate) fn item_options_away(
        &self,
        view: &View,
        item: &Item,
        pane_of: &dyn Fn(crate::mux::TabId) -> Option<String>,
    ) -> Vec<(Offered, Do)> {
        self.menu_away(view, item)
            .0
            .into_iter()
            .filter_map(|c| {
                let kind = views::kind_of(&c.act, &c.label, pane_of)?;
                Some((
                    Offered {
                        label: c.label,
                        kind,
                    },
                    c.act,
                ))
            })
            .collect()
    }

    /// An item's mission control menu, and the notification a pick from it
    /// puts away: a notification's as mission control opens its row
    /// (`notice_row_menu`), none for a row it opens no menu for.
    pub(crate) fn menu_away(&self, view: &View, item: &Item) -> (Vec<choices::Choice>, Notice) {
        if view.id == crate::mission::notifications_view::ID {
            return self.notice_row_menu(item).unwrap_or_default();
        }
        let menu = Self::menu_item_away(view, item);
        (self.item_choices(&view.id, &menu, &view.data.items), None)
    }

    /// What a view's own menu offers away from mission control: the Autopilot view's
    /// Pause or Resume first while autopilot works, as mission control's
    /// menu lists it, then what `view_acts` gives that needs no screen.
    pub(crate) fn view_options_away(&self, view: &View) -> Vec<(Offered, ViewOption)> {
        let mode = &self.autopilot_mode();
        let pilot = (view.id == crate::autopilot::mission_view::ID
            && settings::is_on(settings::Key::AUTOPILOT)
            && mode.on)
            .then(|| {
                let pause = !mode.paused;
                let label = if pause { views::PAUSE } else { views::RESUME };
                (
                    Offered {
                        label: label.to_string(),
                        kind: views::pause_kind(pause),
                    },
                    ViewOption::Pause(pause),
                )
            });
        let facts = view_acts::Facts {
            github: settings::is_on(settings::Key::GITHUB),
            linear: settings::is_on(settings::Key::LINEAR),
            sources: crate::tickets::Set::of(|s| s.is_on()),
            ..view_acts::Facts::default()
        };
        let items = &view.data.items;
        pilot
            .into_iter()
            .chain(
                view_acts::of(Some(&view.id), items, items, &facts)
                    .into_iter()
                    .filter_map(|(label, act)| {
                        let kind = views::whole_kind(&act, &label)?;
                        Some((Offered { label, kind }, ViewOption::Whole(act)))
                    }),
            )
            .collect()
    }

    /// An item's option run away from mission control. A notification is put
    /// away after what is picked in its menu, as mission control's does, and
    /// a Slack message seen: for what a frontend does itself too (going to a
    /// tab, opening or copying a link), which it tells the server of, so
    /// only that is done here.
    pub(crate) fn item_option_run(
        &mut self,
        view: &View,
        item: &Item,
        offered: &Offered,
        act: Do,
    ) -> Result<Ran, String> {
        let notice = self.menu_away(view, item).1;
        let seen = choices::is_slack_message(&view.id, item).then(|| item.clone());
        let after = self.pick_before(&act, &offered.label, seen.as_ref(), &notice);
        let ran = if matches!(offered.kind, Kind::Run(_)) {
            self.act_away(act, &offered.label)
        } else {
            Ok(Ran::Said(String::new()))
        };
        self.pick_after(notice, after);
        ran
    }

    pub(crate) fn view_option_run(&mut self, act: ViewOption) -> Result<Ran, String> {
        match act {
            ViewOption::Pause(pause) => self
                .with(|this: &mut crate::autopilot::Autopilot, ctx| this.pause(ctx, pause))
                .map(Ran::Said),
            ViewOption::Whole(act) => self
                .whole_run(act)
                .map_err(|_| "That one needs the computer's screen.".to_string()),
        }
    }

    /// An item's option run away from mission control: work started in a tab is
    /// typed into its Claude, or opened in a tab of its own, without
    /// bringing either to the front; anything else as mission control
    /// runs it with no client.
    fn act_away(&mut self, act: Do, label: &str) -> Result<Ran, String> {
        match act {
            Do::TypeInto { tab, pane, text } => {
                if !self.panes.contains_key(&pane) {
                    return Err(GONE.into());
                }
                self.type_into_claude(
                    pane,
                    vec![
                        crate::agent::screen::Press::Text(text.clone()),
                        crate::agent::screen::Press::Key(Key::new(KeyCode::Enter, Mods::NONE)),
                    ],
                );
                Ok(Ran::Said(format!(
                    "Typed {text} into tab {}.",
                    self.tab_number(tab)
                )))
            }
            Do::StartIn { dir, work } => {
                let session = self
                    .latest_client()
                    .and_then(|c| self.clients.get(&c))
                    .map(|c| c.session.clone())
                    .or_else(|| self.sessions.first().map(|s| s.name.clone()))
                    .ok_or("No session to open a tab in.")?;
                let dir = if dir.is_dir() {
                    dir
                } else {
                    crate::paths::home()
                };
                let (tab, _) = self.with(|this: &mut crate::work::serve::StartWork, ctx| {
                    this.open_work_tab_in(ctx, &session, &dir, work, Opened::Background)
                })?;
                Ok(Ran::Said(format!(
                    "Opened tab {} for it.",
                    self.tab_number(tab)
                )))
            }
            act => self
                .mission_run(act)
                .map_err(|_| format!("\"{label}\" needs the computer's screen.")),
        }
    }

    /// What an option gave, answered: at once, once its
    /// work is done, or once the server has finished it.
    pub(crate) fn answer_ran(&mut self, ran: Ran, reply: oneshot::Sender<Answer>) {
        let none = || Answer::Reply(ran_reply(Ok(String::new())));
        match ran {
            Ran::Said(text) => {
                let _ = reply.send(Answer::Reply(ran_reply(Ok(text))));
            }
            Ran::Failed(why) => {
                let _ = reply.send(Answer::Reply(ran_reply(Err(why))));
            }
            Ran::Later(work) => {
                if tokio::runtime::Handle::try_current().is_err() {
                    let _ = reply.send(none());
                    return;
                }
                tokio::spawn(async move {
                    let done = work.await.map(Option::unwrap_or_default);
                    let _ = reply.send(Answer::Reply(ran_reply(done)));
                });
            }
            Ran::OffTask(work) => {
                if tokio::runtime::Handle::try_current().is_err() {
                    let _ = reply.send(none());
                    return;
                }
                let tx = self.tx.clone();
                tokio::task::spawn_blocking(move || {
                    let finish = work();
                    let _ = tx.send(crate::mux::part::To::<Remote>::event(
                        RemoteEvent::Finished(Finished { finish, reply }),
                    ));
                });
            }
        }
    }

    /// The server's part of an option, once its work
    /// off the task is done, answered with what it says.
    pub(crate) fn option_finished(&mut self, done: Finished) {
        let said = (done.finish)(self);
        let _ = done.reply.send(Answer::Reply(ran_reply(said)));
    }
}

/// A new note's notification (`day::new_notes::note_notices`).
fn is_note_notice(item: &Item) -> bool {
    item.data.get("kind").and_then(Value::as_str) == Some("note") || item.id.starts_with("note:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_option_that_couldnt_be_done_is_answered_as_failed() {
        let done = ran_reply(Ok(String::new()));
        assert_eq!((done.code, done.stdout.trim()), (0, "Done."));
        let failed = ran_reply(Err("Couldn't take it out".into()));
        assert_ne!(failed.code, 0);
        assert_eq!(failed.stderr.trim(), "Couldn't take it out");
    }

    #[test]
    fn a_new_note_notification_is_known_by_its_kind() {
        let notes = [crate::day::new_notes::NewNote {
            path: "Plans.md".into(),
            title: "Plans".into(),
            source: "Claude".into(),
            at: 0,
        }];
        let notice = &crate::day::new_notes::note_notices(&notes)[0];
        assert!(is_note_notice(notice));
        assert!(!is_note_notice(&Item::new("pr:1", "A PR")));
    }
}
