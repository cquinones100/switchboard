//! What the day's part says of a Slack row's thread to what draws it
//! elsewhere, the core protocol's frontends (`mux::frontends::slack`): when
//! there is more of it to ask for, and its files by their IDs.

use std::collections::HashSet;

use serde_json::Value;

use super::{Day, Playable};
use crate::day::slack_thread::{self, SlackFile};
use crate::items::Item;

impl Day {
    /// When a row's thread, or a picture in it, was last read or failed to
    /// be: it changes once either has.
    pub(crate) fn slack_told_at(&self, item: &Item) -> Option<i64> {
        let key = item.data["thread"].as_str()?;
        let thread = self.slack_threads.get(key).into_iter();
        let files = thread.flat_map(|t| t.files()).map(|f| f.id.as_str());
        let ended = files
            .chain([key])
            .filter_map(|id| self.slack_arrived.get(id));
        ended.copied().max()
    }

    /// A file of the threads held, by its ID.
    pub(crate) fn slack_file(&self, id: &str) -> Option<&SlackFile> {
        let let_go = self.slack_threads_let_go.values();
        let threads = self.slack_threads.values().chain(let_go);
        threads.flat_map(|t| t.files()).find(|f| f.id == id)
    }

    /// Where a file is among those of a row's thread, as a click on it says.
    pub(crate) fn slack_file_place(&self, item: &Item, id: &str) -> Option<usize> {
        let thread = self.slack_threads.get(item.data["thread"].as_str()?)?;
        thread.files().position(|f| f.id == id)
    }

    /// What `p` shows for the chosen Slack message, in the order it steps
    /// through them: the message's own pictures and videos (a video first),
    /// then the rest of its thread's, each as kept on this computer (its
    /// file's ID, name, path, and whether it is a video); and the ID of the
    /// one `clicked` (its place among `Thread::files`), when one was.
    pub fn slack_playable(
        &self,
        item: &Item,
        clicked: Option<usize>,
    ) -> (Vec<Playable>, Option<String>) {
        let get = |k: &str| item.data.get(k).and_then(Value::as_str);
        let (Some(key), Some(ts)) = (get("thread"), get("ts")) else {
            return Default::default();
        };
        let Some(thread) = self.slack_threads.get(key) else {
            return Default::default();
        };
        let mut own: Vec<&slack_thread::SlackFile> = thread
            .messages
            .iter()
            .filter(|m| m.ts == ts)
            .flat_map(|m| m.files.iter())
            .filter(|f| f.drawn())
            .collect();
        own.sort_by_key(|f| !f.is_video());
        let mut order = own.clone();
        order.extend(thread.files());
        // Each file once, where it first comes, so p steps through them all.
        let mut seen = HashSet::new();
        order.retain(|f| seen.insert(f.id.clone()));
        let kept = order
            .into_iter()
            .filter_map(|f| {
                let path = slack_thread::kept(f)?;
                Some((f.id.clone(), f.name.clone(), path, f.is_video()))
            })
            .collect();
        let clicked = clicked
            .and_then(|n| thread.files().nth(n))
            .map(|f| f.id.clone());
        (kept, clicked)
    }
}
