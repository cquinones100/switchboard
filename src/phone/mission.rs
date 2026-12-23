//! Mission control's views on the phone, on the server: the views the
//! phone's stream carries (`phone_views`), built from mission control's
//! own (`mission_views`, `item_choices`, `view_acts::of`) with no picker,
//! neither view kept and a `NoticeLook` of the phone's own, and the two
//! commands its taps send, `phone-item <view> <id> <label>` and
//! `phone-view <view> <label>`, which build the menu again, find the
//! option by its label and run it with no client (`mission_run`,
//! `whole_run`), answering with what it says, which the phone shows as a
//! toast. One the phone leaves out (`views::kind_of`), or no longer
//! offered, is refused. Settings' `phone_views` off sends no views and
//! refuses both. The Usage view goes as its board's numbers
//! (`views::usage_json`), worked out again at most once a minute for it, and
//! refuses both commands: nothing on it acts. The Autopilot view goes
//! with its run (`Autopilot::board`) for its card (board 200), and
//! its Pause and Resume run through `Autopilot::pause`. `remote::views` sorts what
//! they give; this only reaches the server for it. New with the phone's
//! panel.

use std::time::Duration;

use serde_json::Value;
use tokio::sync::oneshot;

use crate::items::Item;
use crate::mission::choices::{self, Do};
use crate::mission::views::View;
use crate::mux::server::{Answer, Reply, Server};
use crate::remote::options::{GONE, Offered};
use crate::remote::views::{self, Kind};
use crate::settings;

/// The longest the views the stream carries are kept before they are
/// worked out again, so a burst of changes builds them once.
pub(crate) const VIEWS_EVERY: Duration = Duration::from_secs(1);

impl Server {
    /// What an item's menu offers on the phone, in mission control's order.
    fn phone_item_options(&self, view: &View, item: &Item) -> Vec<(Offered, Do)> {
        self.item_options_away(view, item, &self.claude_panes_of_tabs())
    }

    /// The views the phone's stream carries, worked out again at most
    /// every `VIEWS_EVERY`: each with its line, what needs you counted and
    /// marked as its first, its groups of items with their options, its
    /// own options, and its words for having none. `None` while Settings'
    /// `phone_views` is off.
    pub(crate) fn phone_views_now(&mut self) -> Option<Value> {
        let shown = self.views_away()?;
        // The run the Autopilot view's card shows (board 200).
        let run = shown
            .iter()
            .any(|v| v.id == crate::autopilot::mission_view::ID)
            .then(|| self.with(|this: &mut crate::autopilot::Autopilot, ctx| this.board(ctx)));
        let pane_of = self.claude_panes_of_tabs();
        let now = crate::util::now_ms().div_euclid(1000);
        let out: Vec<Value> = shown
            .iter()
            .map(|v| {
                if v.id == crate::usage::usage_view::ID {
                    return views::usage_json(v, now, &pane_of);
                }
                let options = |item: &Item| {
                    self.phone_item_options(v, item)
                        .iter()
                        .map(|(o, _)| views::option_json(&o.label, &o.kind))
                        .collect()
                };
                let acts = self
                    .view_options_away(v)
                    .iter()
                    .map(|(o, _)| views::option_json(&o.label, &o.kind))
                    .collect();
                let made = views::view_json(v, &options, acts);
                match &run {
                    Some(run) if v.id == crate::autopilot::mission_view::ID => {
                        views::autopilot_json(made, run.clone())
                    }
                    _ => made,
                }
            })
            .collect();
        Some(Value::Array(out))
    }

    /// The phone's commands over the socket, which aren't answered at
    /// once: `watch`, `phone-item`, `phone-view` and `phone-tab`. The
    /// reply given back when it is none of them.
    pub(crate) fn phone_asked(
        &mut self,
        args: &[String],
        pane: Option<&str>,
        by_hand: bool,
        reply: oneshot::Sender<Answer>,
    ) -> Option<oneshot::Sender<Answer>> {
        match args.first().map(String::as_str) {
            // Never answered: its connection is kept for what changes.
            Some("watch") if args.len() == 1 => {
                self.with(|p: &mut super::serve::Phone, ctx| p.watch(ctx, reply));
            }
            // Answered once the option the phone sent has run, which may
            // take work off this task.
            Some("phone-item" | "phone-view") => self.phone_option_asked(args, by_hand, reply),
            // Answered once the tab's view is read, off this task.
            Some("phone-tab")
                if !matches!(args.get(1).map(String::as_str), Some("--help" | "-h")) =>
            {
                match self.phone_tab_args(&args[1..], pane) {
                    Ok((kind, pane, again)) => self.with(|p: &mut super::serve::Phone, ctx| {
                        p.tab_asked(ctx, &kind, pane, again, reply)
                    }),
                    Err(why) => {
                        let _ = reply.send(Answer::Reply(Reply::fail(why)));
                    }
                }
            }
            _ => return Some(reply),
        }
        None
    }

    /// `phone-item <view> <id> <label>` and `phone-view <view> <label>`:
    /// a tap on an option of an item's menu or of a view's own, from the
    /// phone, run on the computer and answered with what it says once it
    /// is done.
    pub(crate) fn phone_option_asked(
        &mut self,
        args: &[String],
        by_hand: bool,
        reply: oneshot::Sender<Answer>,
    ) {
        let answer = |reply: oneshot::Sender<Answer>, r: Reply| {
            let _ = reply.send(Answer::Reply(r));
        };
        let (view_key, id, label) = match args {
            [c, v, id, label] if c == "phone-item" => (v, Some(id), label),
            [c, v, label] if c == "phone-view" => (v, None, label),
            _ => {
                return answer(
                    reply,
                    Reply::fail("phone-item takes <view> <id> <label>; phone-view <view> <label>"),
                );
            }
        };
        // Only the phone app sends them, which asks first where mission
        // control does: typed in a pane, they would be a way round that
        // question, as `answer` would be round a prompt.
        if by_hand {
            return answer(
                reply,
                Reply::fail("phone-item and phone-view come from the phone app alone"),
            );
        }
        if !settings::is_on(settings::Key::PHONE) {
            return answer(reply, Reply::fail("The phone app is off."));
        }
        let Some(shown) = self.views_away() else {
            return answer(reply, Reply::fail("Mission control on the phone is off."));
        };
        let Some(view) = shown.into_iter().find(|v| v.key() == *view_key) else {
            return answer(reply, Reply::fail(GONE));
        };
        // Usage only shows on the phone.
        if view.id == crate::usage::usage_view::ID {
            return answer(
                reply,
                Reply::fail("Nothing on the Usage view acts from the phone."),
            );
        }
        let ran = match id {
            Some(id) => {
                let Some(item) = view
                    .data
                    .items
                    .iter()
                    .find(|i| i.id == *id && !crate::mission::views::is_header(i))
                    .cloned()
                else {
                    return answer(reply, Reply::fail(GONE));
                };
                let options = self.phone_item_options(&view, &item);
                let Some((offered, act)) = options.into_iter().find(|(o, _)| o.label == *label)
                else {
                    return answer(
                        reply,
                        Reply::fail(phone_refusal(&self.menu_away(&view, &item).0, label)),
                    );
                };
                self.item_option_run(&view, &item, &offered, act)
            }
            None => {
                let options = self.view_options_away(&view);
                let Some((offered, act)) = options.into_iter().find(|(o, _)| o.label == *label)
                else {
                    return answer(reply, Reply::fail(GONE));
                };
                if !matches!(offered.kind, Kind::Run(_)) {
                    return answer(reply, Reply::fail("The phone does that one itself."));
                }
                self.view_option_run(act)
            }
        };
        eprintln!("switchboard server: from your phone: {view_key}: {label}");
        let ran = match ran {
            Ok(ran) => ran,
            Err(why) => return answer(reply, Reply::fail(why)),
        };
        self.answer_ran(ran, reply);
    }
}

/// Why an option the phone sent isn't run: one mission control offers that
/// the phone leaves out, or one no longer offered at all.
fn phone_refusal(offered: &[choices::Choice], label: &str) -> String {
    if offered.iter().any(|c| c.label == label) {
        "The phone leaves that one to the computer's screen.".into()
    } else {
        GONE.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_left_out_option_is_refused_by_name() {
        let offered = vec![choices::Choice {
            key: 'v',
            label: "Read the PR here, in a pane beside".into(),
            act: Do::ReadHere("https://x".into()),
        }];
        assert_eq!(
            phone_refusal(&offered, "Read the PR here, in a pane beside"),
            "The phone leaves that one to the computer's screen."
        );
        assert_eq!(phone_refusal(&offered, "Something else"), GONE);
    }
}
