//! The keys pressed this week, which the Keys view shows: read from the habits
//! files off the server's task while the view is in front.

use std::collections::HashMap;
use std::time::Instant;

use super::habits;
use super::serve::KEEP_EVERY;
use super::{Usage, UsageEvent};
use crate::mux::part::Ctx;
use crate::mux::server::Event;
use crate::settings::{self, Key};
use crate::{paths, util};

impl Usage {
    /// The Keys view is in front: the week's presses are read now when
    /// they haven't been within `KEEP_EVERY`, and kept up to date while it
    /// stays.
    pub fn want_key_counts(&mut self, ctx: &mut dyn Ctx) {
        let now = Instant::now();
        self.keys_wanted = Some(now);
        if self
            .keys_asked
            .is_none_or(|at| now.duration_since(at) >= KEEP_EVERY)
        {
            self.keys_refresh(ctx);
        }
    }

    /// Reads the last seven days' presses off the task; with `habits` off,
    /// forgets them.
    pub(super) fn keys_refresh(&mut self, ctx: &mut dyn Ctx) {
        self.keys_asked = Some(Instant::now());
        if !settings::is_on(Key::HABITS) {
            self.week_keys.clear();
            return;
        }
        let tx = ctx.queue();
        let job = move || {
            let tally = habits::tally(&paths::state_dir(), 7, util::now_ms());
            let counts = tally.of_kind("key").into_iter().collect();
            let _ = tx.send(Event::to::<Usage>(UsageEvent::Keys(counts)));
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::spawn_blocking(job);
        }
    }

    /// The keys pressed in the last seven days as last read, for a frontend,
    /// which is told of them once a minute rather than at each key.
    pub fn keys_read(&self) -> &HashMap<String, u64> {
        &self.week_keys
    }

    /// The keys pressed in the last seven days by their notation, what
    /// hasn't been written yet included; empty with `habits` off.
    pub fn keys_week(&self) -> HashMap<String, u64> {
        if !settings::is_on(Key::HABITS) {
            return HashMap::new();
        }
        let mut out = self.week_keys.clone();
        for ((kind, name), n) in &self.pending {
            if kind == "key" {
                *out.entry(name.clone()).or_insert(0) += n;
            }
        }
        out
    }
}
