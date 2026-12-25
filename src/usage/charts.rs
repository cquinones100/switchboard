//! What UX 2.0's Usage board draws (src/usage/usage_view.rs), worked
//! out off the server's task from files: when in the day each session
//! spent, which tab ran it, how fast each rate limit is filling, and the
//! request audit by hour and by what made the requests. New with board 24
//! of the UX 2.0 canvas ("Usage as charts"), with no tmux-version file
//! behind it.
//!
//! The statusline keeps one total a session a day (`spend-<session>`),
//! which says nothing of when it was spent, so it also appends each amount
//! it adds to the day's log, `usage/spent-<day>.tsv`, a line
//! `<epoch>\t<session>\t<dollars added>\t<model>` (`log_spent`), kept
//! `KEEP_DAYS`. The model is the one the session ran as it spent the
//! amount, so a day's spend splits by model (`by_model`) though a session
//! changes model; a line from before the model was logged, and what a
//! session's total has past its logged amounts, counts under the model the
//! session runs now (`context/<session>`).
//! A session is tied to its tab by the survey of which pane runs which
//! Claude, which writes `usage/sessions-tabs.tsv`, a line
//! `<day>\t<session>\t<tab number>\t<tab name>\t<color>`, so a tab closed
//! since still has its number, name and color on the chart. Today's totals
//! stay the `spend-` files', so the board's total and the plain list's
//! agree; the log places them in time.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::sessions::{
    context_of, limit_keys, limit_name, shares_today, spent_of_limit, usage_dir, window_now,
};
use crate::items::{Item, Target};
use crate::mux::TabId;
use crate::requests::Tally;
use crate::util;

/// Days of the spend log and the tabs' file kept: the week the board shows
/// and one more.
pub const KEEP_DAYS: i64 = 8;
/// The chart's step through today.
pub const QUARTER_MS: i64 = 15 * 60 * 1000;
const DAY_MS: i64 = 86_400_000;
/// How far into a window its pace is worth saying.
const PACE_AFTER_SECS: i64 = 15 * 60;
/// The fewest hours today's chart shows.
const MIN_HOURS: i64 = 4;
/// A rate is per hour of at least this much.
const RATE_FLOOR_HOURS: f64 = 0.25;

fn spent_file(state: &Path, day: &str) -> PathBuf {
    usage_dir(state).join(format!("spent-{day}.tsv"))
}

fn tabs_file(state: &Path) -> PathBuf {
    usage_dir(state).join("sessions-tabs.tsv")
}

/// What a spend file's change added today: its record's dollars now less
/// what they were, when it was the same day; nothing when they didn't grow.
pub fn added(old: &str, new: &str, today: &str) -> Option<f64> {
    let spent_of = |text: &str| -> f64 {
        let record = text.lines().last().unwrap_or("");
        let mut fields = record.split('\t');
        if fields.next() != Some(today) {
            return 0.0;
        }
        fields
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let more = spent_of(new) - spent_of(old);
    (more > 0.000_05).then_some(more)
}

/// Appends what a session just spent to today's log; the first line of a
/// day prunes the logs past `KEEP_DAYS`.
pub fn log_spent(
    state: &Path,
    today: &str,
    session: &str,
    model: &str,
    dollars: f64,
    now_secs: i64,
) {
    let file = spent_file(state, today);
    if !file.exists() {
        prune_spent(state, now_secs * 1000);
    }
    let model = clean(model);
    let model = model.trim();
    let line = if model.is_empty() {
        format!("{now_secs}\t{session}\t{dollars:.4}\n")
    } else {
        format!("{now_secs}\t{session}\t{dollars:.4}\t{model}\n")
    };
    util::append_quietly(&file, line);
}

/// Removes the spend logs from before `KEEP_DAYS` ago.
pub fn prune_spent(state: &Path, now_ms: i64) {
    let oldest = util::ymd(&util::local_at_ms(now_ms - KEEP_DAYS * DAY_MS));
    let Ok(entries) = fs::read_dir(usage_dir(state)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(day) = name
            .strip_prefix("spent-")
            .and_then(|n| n.strip_suffix(".tsv"))
            && day.len() == 10
            && *day < *oldest
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// A tab as the survey saw it run a session: the tab while it is open, the
/// server process it is a tab of (its pid, which `switchboard upgrade`
/// keeps and a restart changes, since a restarted server may give a closed
/// tab's id to another), its number in its session, its name and its color
/// (`rrggbb`).
#[derive(Clone, Debug, PartialEq)]
pub struct TabSeen {
    pub session: String,
    pub tab: Option<u32>,
    pub server: u32,
    pub index: usize,
    pub name: String,
    pub color: Option<String>,
}

fn clean(text: &str) -> String {
    text.replace(['\t', '\n'], " ")
}

/// The tabs' file as it is: each session's latest line.
fn read_tabs(state: &Path) -> Vec<(String, TabSeen)> {
    let text = fs::read_to_string(tabs_file(state)).unwrap_or_default();
    let mut out: Vec<(String, TabSeen)> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (day, session, index, name, color, tab, server) = match f[..] {
            [day, session, index, name, color, tab, server] => (
                day,
                session,
                index,
                name,
                color,
                tab.parse().ok(),
                server.parse().unwrap_or(0),
            ),
            _ => continue,
        };
        let seen = TabSeen {
            session: session.to_string(),
            tab,
            server,
            index: index.parse().unwrap_or(0),
            name: name.to_string(),
            color: (!color.is_empty()).then(|| color.to_string()),
        };
        out.retain(|(_, s)| s.session != session);
        out.push((day.to_string(), seen));
    }
    out
}

/// Keeps which tab runs each session now, writing the file only when a
/// session is new to it today or its tab's name or color changed, and
/// leaving out the lines past `KEEP_DAYS`.
pub fn keep_tabs(state: &Path, now_ms: i64, open: &[TabSeen]) {
    let today = util::ymd(&util::local_at_ms(now_ms));
    let oldest = util::ymd(&util::local_at_ms(now_ms - KEEP_DAYS * DAY_MS));
    let mut kept = read_tabs(state);
    let before = kept.len();
    kept.retain(|(day, _)| *day >= oldest);
    let mut changed = kept.len() != before;
    // An open tab's earlier sessions take its number, name and color as
    // they are now, a Claude running in it or not, so it is shown so once
    // it closes.
    for seen in open.iter().filter(|s| s.tab.is_some() && s.server != 0) {
        for (_, k) in kept.iter_mut() {
            let same_tab = k.tab == seen.tab && k.server == seen.server;
            if same_tab && (k.index != seen.index || k.name != seen.name || k.color != seen.color) {
                k.index = seen.index;
                k.name = seen.name.clone();
                k.color = seen.color.clone();
                changed = true;
            }
        }
    }
    for seen in open.iter().filter(|s| !s.session.is_empty()) {
        let same = kept.iter().any(|(day, s)| {
            *day == today
                && s.session == seen.session
                && s.tab == seen.tab
                && s.server == seen.server
                && s.index == seen.index
                && s.name == seen.name
                && s.color == seen.color
        });
        if !same {
            kept.retain(|(_, s)| s.session != seen.session);
            kept.push((today.clone(), seen.clone()));
            changed = true;
        }
    }
    if !changed {
        return;
    }
    let text: String = kept
        .iter()
        .map(|(day, s)| {
            format!(
                "{day}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                clean(&s.session),
                s.index,
                clean(&s.name),
                s.color.as_deref().unwrap_or(""),
                s.tab.map(|t| t.to_string()).unwrap_or_default(),
                s.server
            )
        })
        .collect();
    let _ = util::write_atomic(tabs_file(state), text);
}

/// A tab's spend over a span, and its share of the span's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TabSpend {
    /// Which tab: `tab:<id>` while open, else its number and name.
    pub key: String,
    pub tab: Option<u32>,
    pub index: usize,
    pub name: String,
    pub color: Option<String>,
    pub spent: f64,
    pub share: f64,
    /// Its first spend the log has in the span, and its dollars an hour
    /// since.
    pub first_ms: Option<i64>,
    pub rate: Option<f64>,
}

/// A session's spend over a span, or an open one's that spent nothing in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSpend {
    pub id: String,
    /// The last prompt you gave it, where it is known.
    pub title: Option<String>,
    /// The tab it ran in, as `TabSpend` has it.
    pub tab_key: String,
    pub tab: Option<u32>,
    pub tab_name: String,
    pub spent: f64,
    pub first_ms: Option<i64>,
    pub rate: Option<f64>,
    /// The prompts you gave it, over its whole life.
    pub turns: Option<usize>,
    /// What it spent with each model, the most first.
    pub models: Vec<(String, f64)>,
    /// How full an open one's context is, in percent.
    pub context: Option<f64>,
    /// The bins it spent in, each by its place and its dollars.
    pub bins: Vec<(usize, f64)>,
}

/// What a session's transcript says of it: its last prompt and how many you
/// gave it.
pub type Told = HashMap<String, (String, usize)>;

/// A span's spend: the total, its bins (each tab's dollars, in `tabs`'
/// order), the first bin's start and each one's length.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpanSpend {
    pub total: f64,
    pub start_ms: i64,
    pub bin_ms: i64,
    pub bins: Vec<Vec<f64>>,
    pub tabs: Vec<TabSpend>,
    /// The most spent first.
    #[serde(default)]
    pub sessions: Vec<SessionSpend>,
}

/// A rate limit's window as the statusline last saw it, and where it ends
/// up at the pace it has filled so far.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub key: String,
    pub name: String,
    pub used: f64,
    pub resets_at: i64,
    pub pace: Option<f64>,
    pub detail: Option<String>,
}

/// A model's spend today, and its share of the day's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelSpend {
    pub name: String,
    pub spent: f64,
    pub share: f64,
}

/// What spend no model is known for is counted under: a session whose
/// `context/<session>` is gone, logged before the log named the model.
pub const NO_MODEL: &str = "model not recorded";

/// Everything the board draws.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub today: SpanSpend,
    pub week: SpanSpend,
    /// Today's spend by model, the most spent first.
    #[serde(default)]
    pub by_model: Vec<ModelSpend>,
    pub limits: Vec<Limit>,
    /// When the statusline last wrote the limits.
    pub limits_at: Option<i64>,
    /// The request audit's today and week, while it is on.
    pub requests: Option<(Tally, Tally)>,
    pub requests_file: String,
}

/// A window's length, for its pace: a window of a model's own
/// (`seven_day_<model>`) is as long as the one it is named after.
fn window_secs(key: &str) -> Option<i64> {
    if key.starts_with("five_hour") {
        Some(5 * 3600)
    } else if key.starts_with("seven_day") {
        Some(7 * 86400)
    } else {
        None
    }
}

/// Where a window ends up by its reset at the pace it has filled: what is
/// used over the time gone, times the window; none in its first minutes.
pub fn pace(used: f64, window: i64, resets_at: i64, now: i64) -> Option<f64> {
    let gone = window - (resets_at - now);
    (gone >= PACE_AFTER_SECS && gone <= window).then(|| used * window as f64 / gone as f64)
}

fn limits(state: &Path, now: i64) -> Vec<Limit> {
    let limits = util::read_json(usage_dir(state).join("limits")).unwrap_or(Value::Null);
    let mut out = Vec::new();
    for key in limit_keys(&limits) {
        let window = &limits[key.as_str()];
        let Some((used, resets_at)) = window_now(window, now) else {
            continue;
        };
        let detail = spent_of_limit(window);
        out.push(Limit {
            name: limit_name(&key),
            used,
            resets_at,
            pace: window_secs(&key).and_then(|w| pace(used, w, resets_at, now)),
            detail,
            key,
        });
    }
    out
}

/// A line of a day's log.
#[derive(Clone)]
struct Logged {
    at: i64,
    session: String,
    dollars: f64,
    model: Option<String>,
}

fn read_log(state: &Path, day: &str) -> Vec<Logged> {
    let text = fs::read_to_string(spent_file(state, day)).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            let at: i64 = f.next()?.trim().parse().ok()?;
            let session = f.next()?.to_string();
            let dollars: f64 = f.next()?.trim().parse().ok()?;
            let model = f.next().map(str::trim).filter(|m| !m.is_empty());
            (dollars > 0.0).then(|| Logged {
                at: at * 1000,
                session,
                dollars,
                model: model.map(str::to_string),
            })
        })
        .collect()
}

/// Today's spend by model, the most spent first: each session's logged
/// amounts under the model the log names, and the rest of its total (a
/// line with no model, what the log doesn't have) under the model it runs
/// now, else under `NO_MODEL`. A session's total is its spend file's, and
/// never less than what the log has for it, as a tab's is.
fn by_model(state: &Path, today: &str, shares: &[(String, f64)]) -> Vec<ModelSpend> {
    let text = fs::read_to_string(spent_file(state, today)).unwrap_or_default();
    let mut logged: HashMap<String, f64> = HashMap::new();
    let mut named: HashMap<String, f64> = HashMap::new();
    let mut models: Vec<ModelSpend> = Vec::new();
    let add = |models: &mut Vec<ModelSpend>, name: &str, dollars: f64| match models
        .iter_mut()
        .find(|m| m.name == name)
    {
        Some(m) => m.spent += dollars,
        None => models.push(ModelSpend {
            name: name.to_string(),
            spent: dollars,
            share: 0.0,
        }),
    };
    for line in text.lines() {
        let mut f = line.split('\t');
        let (Some(_), Some(session), Some(dollars)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let Some(dollars) = dollars.trim().parse::<f64>().ok().filter(|d| *d > 0.0) else {
            continue;
        };
        *logged.entry(session.to_string()).or_insert(0.0) += dollars;
        if let Some(model) = f.next().map(str::trim).filter(|m| !m.is_empty()) {
            *named.entry(session.to_string()).or_insert(0.0) += dollars;
            add(&mut models, model, dollars);
        }
    }
    let mut totals: HashMap<&str, f64> = shares.iter().map(|(s, d)| (s.as_str(), *d)).collect();
    for (session, sum) in &logged {
        let total = totals.entry(session.as_str()).or_insert(0.0);
        *total = total.max(*sum);
    }
    let mut totals: Vec<(&str, f64)> = totals.into_iter().collect();
    totals.sort_by(|a, b| a.0.cmp(b.0));
    for (session, total) in totals {
        let rest = total - named.get(session).copied().unwrap_or(0.0);
        if rest <= 0.000_05 {
            continue;
        }
        let now = context_of(state, session).1.filter(|m| m != "null");
        add(&mut models, now.as_deref().unwrap_or(NO_MODEL), rest);
    }
    let total = models.iter().fold(0.0, |all, m| all + m.spent);
    for m in &mut models {
        m.share = if total > 0.0 { m.spent / total } else { 0.0 };
    }
    models.sort_by(|a, b| b.spent.total_cmp(&a.spent).then(a.name.cmp(&b.name)));
    models
}

/// Which tab a session ran in: its open tab's, else the one the tabs' file
/// last saw, else one for the sessions no tab is known for.
fn tab_of(session: &str, open: &[TabSeen], kept: &[(String, TabSeen)]) -> TabSpend {
    if let Some(t) = open
        .iter()
        .find(|t| !t.session.is_empty() && t.session == session)
    {
        return TabSpend {
            key: t.tab.map_or_else(
                || format!("closed:{} {}", t.index, t.name),
                |id| format!("tab:{id}"),
            ),
            tab: t.tab,
            index: t.index,
            name: t.name.clone(),
            color: t.color.clone(),
            ..TabSpend::default()
        };
    }
    if let Some((_, t)) = kept.iter().find(|(_, t)| t.session == session) {
        // An earlier session of a tab still open is that tab's, renamed or
        // moved since: the same tab id of the same server process.
        let still_open = open
            .iter()
            .find(|o| o.tab.is_some() && o.tab == t.tab && o.server != 0 && o.server == t.server);
        if let Some(o) = still_open {
            return TabSpend {
                key: format!("tab:{}", o.tab.unwrap_or_default()),
                tab: o.tab,
                index: o.index,
                name: o.name.clone(),
                color: o.color.clone(),
                ..TabSpend::default()
            };
        }
        // A closed tab is one by its id and server, under its latest name
        // and color, however many sessions it ran or names it had.
        let Some(id) = t.tab.filter(|_| t.server != 0) else {
            return TabSpend {
                key: format!("closed:{} {}", t.index, t.name),
                index: t.index,
                name: t.name.clone(),
                color: t.color.clone(),
                ..TabSpend::default()
            };
        };
        let latest = kept
            .iter()
            .rev()
            .map(|(_, k)| k)
            .find(|k| k.tab == t.tab && k.server == t.server)
            .unwrap_or(t);
        return TabSpend {
            key: format!("closed:{}:{id}", t.server),
            index: latest.index,
            name: latest.name.clone(),
            color: latest.color.clone(),
            ..TabSpend::default()
        };
    }
    TabSpend {
        key: "other".into(),
        name: "sessions outside a tab".into(),
        ..TabSpend::default()
    }
}

/// A span's spend from each session's total and its logged amounts: the
/// totals by tab, the logged amounts in bins from `start_ms`.
#[allow(clippy::too_many_arguments)]
fn span(
    totals: &[(String, f64)],
    logged: &[Logged],
    start_ms: i64,
    bin_ms: i64,
    bins: usize,
    bin_of: &dyn Fn(i64) -> Option<usize>,
    now_ms: i64,
    tab: &dyn Fn(&str) -> TabSpend,
) -> SpanSpend {
    let mut tabs: Vec<TabSpend> = Vec::new();
    let at_of = |session: &str, tabs: &mut Vec<TabSpend>| -> usize {
        let t = tab(session);
        match tabs.iter().position(|x| x.key == t.key) {
            Some(i) => i,
            None => {
                tabs.push(t);
                tabs.len() - 1
            }
        }
    };
    for (session, spent) in totals {
        let i = at_of(session, &mut tabs);
        tabs[i].spent += spent;
    }
    let mut placed: Vec<(usize, usize, f64)> = Vec::new();
    let mut logged_sum: HashMap<usize, f64> = HashMap::new();
    for Logged {
        at,
        session,
        dollars,
        ..
    } in logged
    {
        let i = at_of(session, &mut tabs);
        tabs[i].first_ms = Some(tabs[i].first_ms.map_or(*at, |f: i64| f.min(*at)));
        *logged_sum.entry(i).or_insert(0.0) += dollars;
        if let Some(bin) = bin_of(*at) {
            let bin = bin.min(bins.saturating_sub(1));
            placed.push((bin, i, *dollars));
        }
    }
    // A tab's total is never less than what the log placed for it.
    for (i, sum) in logged_sum {
        tabs[i].spent = tabs[i].spent.max(sum);
    }
    // Sorted by spend, the bins' parts in the same order.
    let mut order: Vec<usize> = (0..tabs.len()).collect();
    order.sort_by(|a, b| tabs[*b].spent.total_cmp(&tabs[*a].spent));
    let place_of: HashMap<usize, usize> = order.iter().enumerate().map(|(p, i)| (*i, p)).collect();
    let tabs: Vec<TabSpend> = order.iter().map(|i| tabs[*i].clone()).collect();
    let mut grid = vec![vec![0.0; tabs.len()]; bins];
    for (bin, i, dollars) in placed {
        grid[bin][place_of[&i]] += dollars;
    }
    let total = tabs.iter().fold(0.0, |all, t| all + t.spent);
    let tabs = tabs
        .into_iter()
        .map(|mut t| {
            t.share = if total > 0.0 { t.spent / total } else { 0.0 };
            t.rate = t.first_ms.map(|first| rate(t.spent, first, now_ms));
            t
        })
        .collect::<Vec<_>>();
    SpanSpend {
        total,
        start_ms,
        bin_ms,
        bins: grid,
        tabs,
        sessions: Vec::new(),
    }
}

/// Each session of a span by its spend: its logged amounts in their bins,
/// what its total has past them under the model it runs now (and in the bin
/// `rest_in`, where one holds a whole day), and the open ones that spent
/// nothing.
struct Sessions<'a> {
    state: &'a Path,
    open: &'a [TabSeen],
    told: &'a Told,
    tab: &'a dyn Fn(&str) -> TabSpend,
    now_ms: i64,
}

impl Sessions<'_> {
    fn of(
        &self,
        totals: &[(String, f64)],
        logged: &[Logged],
        bin_of: &dyn Fn(i64) -> Option<usize>,
        rest_in: Option<usize>,
    ) -> Vec<SessionSpend> {
        let is_open = |id: &str| self.open.iter().any(|t| t.session == id);
        let mut found: Vec<SessionSpend> = Vec::new();
        let mut at_of: HashMap<String, usize> = HashMap::new();
        let ids = totals.iter().map(|(id, _)| id.as_str());
        let ids = ids.chain(logged.iter().map(|l| l.session.as_str()));
        let open = self.open.iter().map(|t| t.session.as_str());
        for id in ids.chain(open).filter(|id| !id.is_empty()) {
            if at_of.contains_key(id) {
                continue;
            }
            let tab = (self.tab)(id);
            let told = self.told.get(id);
            at_of.insert(id.to_string(), found.len());
            found.push(SessionSpend {
                id: id.to_string(),
                title: told.map(|(t, _)| t.clone()).filter(|t| !t.is_empty()),
                tab_key: tab.key,
                tab: tab.tab,
                tab_name: tab.name,
                turns: told.map(|(_, turns)| *turns),
                ..SessionSpend::default()
            });
        }
        let add = |s: &mut SessionSpend, model: &str, dollars: f64| match s
            .models
            .iter_mut()
            .find(|(m, _)| m == model)
        {
            Some((_, spent)) => *spent += dollars,
            None => s.models.push((model.to_string(), dollars)),
        };
        let place = |s: &mut SessionSpend, bin: usize, dollars: f64| match s
            .bins
            .iter_mut()
            .find(|(b, _)| *b == bin)
        {
            Some((_, spent)) => *spent += dollars,
            None => s.bins.push((bin, dollars)),
        };
        let mut unnamed: HashMap<usize, f64> = HashMap::new();
        for line in logged {
            let Some(&i) = at_of.get(&line.session) else {
                continue;
            };
            let s = &mut found[i];
            s.spent += line.dollars;
            s.first_ms = Some(s.first_ms.map_or(line.at, |f| f.min(line.at)));
            match &line.model {
                Some(model) => add(s, model, line.dollars),
                None => *unnamed.entry(i).or_insert(0.0) += line.dollars,
            }
            if let Some(bin) = bin_of(line.at) {
                place(s, bin, line.dollars);
            }
        }
        for (id, total) in totals {
            let Some(&i) = at_of.get(id) else { continue };
            let s = &mut found[i];
            let rest = total - s.spent;
            if rest <= 0.000_05 {
                continue;
            }
            s.spent = *total;
            *unnamed.entry(i).or_insert(0.0) += rest;
            if let Some(bin) = rest_in {
                place(s, bin, rest);
            }
        }
        for (i, s) in found.iter_mut().enumerate() {
            let (used, model) = context_of(self.state, &s.id);
            if is_open(&s.id) {
                s.context = used;
            }
            if let Some(rest) = unnamed.get(&i) {
                let model = model.filter(|m| m != "null");
                add(s, model.as_deref().unwrap_or(NO_MODEL), *rest);
            }
            s.models.sort_by(|a, b| b.1.total_cmp(&a.1));
            s.bins.sort_by_key(|(bin, _)| *bin);
            s.rate = s.first_ms.map(|first| rate(s.spent, first, self.now_ms));
        }
        found.sort_by(|a, b| b.spent.total_cmp(&a.spent).then(a.id.cmp(&b.id)));
        found
    }
}

/// Dollars an hour since `first_ms`.
fn rate(spent: f64, first_ms: i64, now_ms: i64) -> f64 {
    spent / ((now_ms - first_ms) as f64 / 3_600_000.0).max(RATE_FLOOR_HOURS)
}

/// The board's model at `now_ms`: today by quarter hour from the hour of
/// its first logged spend, the week by day, each tab's spend, share and
/// rate, each session's (`told` naming it), the limits with their pace, and
/// the requests when audited.
pub fn model(
    state: &Path,
    now_ms: i64,
    open: &[TabSeen],
    told: &Told,
    requests: Option<(Tally, Tally)>,
) -> Model {
    let now = util::local_at_ms(now_ms);
    let today = util::ymd(&now);
    let kept = read_tabs(state);
    let tab = |session: &str| tab_of(session, open, &kept);
    let shares = shares_today(state, &today);
    let log_today = read_log(state, &today);
    let first = log_today.iter().map(|l| l.at).min().unwrap_or(now_ms);
    // The hour as the local clock has it, and at least `MIN_HOURS` of the
    // day, so a morning's first quarter isn't the whole chart.
    let offset_ms = now.offset().seconds() as i64 * 1000;
    let midnight = now
        .start_of_day()
        .map(|z| z.timestamp().as_millisecond())
        .unwrap_or(now_ms - (now_ms + offset_ms).rem_euclid(DAY_MS));
    let first = first.min((now_ms - (MIN_HOURS - 1) * 3_600_000).max(midnight));
    let start = first - (first + offset_ms).rem_euclid(3_600_000);
    let bins = (((now_ms - start) / QUARTER_MS) as usize + 1).min(96);
    let quarter =
        |at: i64| (at >= start).then(|| (((at - start) / QUARTER_MS) as usize).min(bins - 1));
    let sessions = Sessions {
        state,
        open,
        told,
        tab: &tab,
        now_ms,
    };
    let today_span = SpanSpend {
        sessions: sessions.of(&shares, &log_today, &quarter, None),
        ..span(
            &shares, &log_today, start, QUARTER_MS, bins, &quarter, now_ms, &tab,
        )
    };

    // The week by the calendar, so a day of 23 or 25 hours is one day.
    let date_back = |back: i64| now.date().checked_sub(jiff::Span::new().days(back)).ok();
    let ymd = |d: jiff::civil::Date| format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day());
    let week_start = date_back(6)
        .and_then(|d| d.to_zoned(now.time_zone().clone()).ok())
        .map(|z| z.timestamp().as_millisecond())
        .unwrap_or(midnight - 6 * DAY_MS);
    let today_date = now.date();
    let tz = now.time_zone().clone();
    let day_of = |at: i64| -> Option<usize> {
        let date = jiff::Timestamp::from_millisecond(at)
            .ok()?
            .to_zoned(tz.clone())
            .date();
        let back = (today_date - date).get_days();
        (0..7).contains(&back).then(|| (6 - back) as usize)
    };
    let mut week_log = Vec::new();
    let mut week_totals: HashMap<String, f64> = HashMap::new();
    for back in (1..7).rev() {
        let Some(day) = date_back(back) else {
            continue;
        };
        for line in read_log(state, &ymd(day)) {
            *week_totals.entry(line.session.clone()).or_insert(0.0) += line.dollars;
            week_log.push(line);
        }
    }
    let every_line = [week_log.clone(), log_today.clone()].concat();
    // Today's bin holds today's totals, which the log may not have whole.
    let mut today_in_week = Vec::new();
    for (session, spent) in &shares {
        *week_totals.entry(session.clone()).or_insert(0.0) += spent;
        let first_today = log_today
            .iter()
            .filter(|l| l.session == *session)
            .map(|l| l.at)
            .min()
            .unwrap_or(midnight.max(now_ms - 1));
        today_in_week.push(Logged {
            at: first_today,
            session: session.clone(),
            dollars: *spent,
            model: None,
        });
    }
    week_log.extend(today_in_week);
    let mut week_totals: Vec<(String, f64)> = week_totals.into_iter().collect();
    week_totals.sort_by(|a, b| a.0.cmp(&b.0));
    let week_span = SpanSpend {
        sessions: sessions.of(&week_totals, &every_line, &day_of, Some(6)),
        ..span(
            &week_totals,
            &week_log,
            week_start,
            DAY_MS,
            7,
            &day_of,
            now_ms,
            &tab,
        )
    };

    let limits_at = fs::metadata(usage_dir(state).join("limits"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64);
    Model {
        today: today_span,
        week: week_span,
        by_model: by_model(state, &today, &shares),
        limits: limits(state, now_ms.div_euclid(1000)),
        limits_at,
        requests,
        requests_file: format!("requests/{today}.tsv"),
    }
}

/// Whether a row of the Usage view is one the cursor passes over (today's
/// total, a limit, the requests' total, what isn't counted).
pub fn is_still(item: &Item) -> bool {
    item.data.get("still").and_then(Value::as_bool) == Some(true)
}

/// Whether a row of the Usage view is a service with requests this week but
/// none today, which today's board leaves out and the cursor passes over.
pub fn is_week_only(item: &Item) -> bool {
    item.data.get("week_only").and_then(Value::as_bool) == Some(true)
}

/// The model the board draws, carried by the view's first row.
pub fn model_of(items: &[Item]) -> Option<Model> {
    let first = items.first()?;
    serde_json::from_value(first.data.get("model")?.clone()).ok()
}

/// The Usage view's rows with the board's model: the list's rows, the
/// total carrying the model, then, after the limits, a row per model that
/// spent today and a row per tab that spent this week, today's first, and
/// a row for each service with requests this week but none today; what
/// isn't a tab or a service passed over.
pub fn items(base: Vec<Item>, model: &Model) -> Vec<Item> {
    let week_only: Vec<Item> = model
        .requests
        .as_ref()
        .map(|(today, week)| {
            week.services
                .iter()
                .filter(|s| {
                    !today
                        .services
                        .iter()
                        .any(|t| t.service.eq_ignore_ascii_case(&s.service))
                })
                .map(|s| {
                    Item::new(
                        format!("requests:{}", s.service),
                        format!("  {} 0", s.service),
                    )
                    .detail(format!("none today, {} this week", s.total))
                    .data(serde_json::json!({ "week_only": true }))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut week_only = Some(week_only);
    let mut out = Vec::new();
    let mut tabs: Vec<&TabSpend> = model.today.tabs.iter().collect();
    for t in &model.week.tabs {
        if !tabs.iter().any(|x| x.key == t.key) {
            tabs.push(t);
        }
    }
    let model_rows = model.by_model.iter().map(|m| {
        Item::new(
            format!("model:{}", m.name),
            format!("{} ${:.2}", m.name, m.spent),
        )
        .detail(format!(
            "{}% of today's spend",
            (m.share * 100.0).round() as i64
        ))
        .data(serde_json::json!({ "still": true }))
    });
    let mut tab_rows = Some(
        model_rows
            .chain(tabs.iter().map(|t| {
                let today = model.today.tabs.iter().find(|x| x.key == t.key);
                let detail = match today {
                    Some(d) => format!(
                        "${:.2} today · {}% of the day",
                        d.spent,
                        (d.share * 100.0).round() as i64
                    ),
                    None => "nothing today".into(),
                };
                let row = Item::new(format!("tab:{}", t.key), format!("{} {}", t.index, t.name))
                    .detail(detail)
                    .data(serde_json::json!({ "tab_key": t.key }));
                match t.tab {
                    Some(id) => row.target(Target::Tab(TabId(id))),
                    None => row,
                }
            }))
            .collect::<Vec<_>>(),
    );
    for mut item in base {
        if item.id == "requests:uncounted"
            && let Some(rows) = week_only.take()
        {
            out.extend(rows);
        }
        let is_service = item.id.starts_with("requests:") && item.id != "requests:uncounted";
        let mut data = match item.data.take() {
            Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        if !is_service {
            data.insert("still".into(), Value::Bool(true));
        }
        let first = item.id == "spent";
        if first {
            data.insert("summary".into(), Value::Bool(true));
            data.insert(
                "model".into(),
                serde_json::to_value(model).unwrap_or(Value::Null),
            );
        }
        item.data = Value::Object(data);
        // The models and the tabs after the total and the limits, so a long
        // list of tabs never leaves the limits below every row the cursor
        // reaches.
        let past_the_limits = !first && !item.id.starts_with("limit:");
        if past_the_limits && let Some(rows) = tab_rows.take() {
            out.extend(rows);
        }
        out.push(item);
    }
    if let Some(rows) = tab_rows.take() {
        out.extend(rows);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sb-charts-{name}-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(usage_dir(&dir)).unwrap();
        dir
    }

    /// Today at `h:m` on this computer's clock, in milliseconds.
    fn at(h: i8, m: i8) -> i64 {
        util::local_now()
            .date()
            .at(h, m, 0, 0)
            .to_zoned(jiff::tz::TimeZone::system())
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn seen(session: &str, tab: Option<u32>, index: usize, name: &str) -> TabSeen {
        TabSeen {
            session: session.into(),
            tab,
            server: 1,
            index,
            name: name.into(),
            color: Some("23ef59".into()),
        }
    }

    #[test]
    fn a_spend_record_adds_only_what_grew_today() {
        let today = "2026-11-11";
        let old = format!("{today}\t1.5000\t1.5\t300\t2");
        let new = format!("{today}\t2.2500\t2.25\t300\t2");
        assert!((added(&old, &new, today).unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(added(&new, &new, today), None);
        // Yesterday's record counts from nothing.
        let yesterday = "2026-11-10\t9.0000\t9\t300\t2";
        let first = format!("{today}\t0.5000\t9.5\t300\t2");
        assert!((added(yesterday, &first, today).unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(added("", "", today), None);
    }

    #[test]
    fn each_session_has_its_bins_its_models_and_what_it_was_told() {
        let state = temp("sessions");
        let now = at(12, 7);
        let today = util::ymd(&util::local_at_ms(now));
        let yesterday = util::ymd(&util::local_at_ms(at(10, 0) - DAY_MS));
        let usage = usage_dir(&state);
        fs::create_dir_all(state.join("context")).unwrap();
        fs::write(state.join("context/a"), "40\tSonnet").unwrap();
        fs::write(usage.join("spend-a"), format!("{today}\t3.0000\t3\t1\t2")).unwrap();
        let line = |ms: i64, spent: &str| format!("{}\ta\t{spent}\tOpus\n", ms / 1000);
        let log = line(at(10, 5), "0.5") + &line(at(10, 10), "1.5");
        fs::write(usage.join(format!("spent-{today}.tsv")), log).unwrap();
        let before = line(at(10, 0) - DAY_MS, "4.0");
        fs::write(usage.join(format!("spent-{yesterday}.tsv")), before).unwrap();
        let told = Told::from([("a".into(), ("Plan it".into(), 7))]);
        let open = [
            seen("a", Some(7), 7, "api"),
            seen("idle", Some(8), 8, "docs"),
        ];
        let model = model(&state, now, &open, &told, None);
        let [a, idle] = &model.today.sessions[..] else {
            panic!("{:?}", model.today.sessions)
        };
        assert_eq!((a.title.as_deref(), a.turns), (Some("Plan it"), Some(7)));
        assert_eq!((a.tab_key.as_str(), a.context), ("tab:7", Some(40.0)));
        // From 9:00; what the log doesn't have is under the model it runs now.
        assert_eq!(a.bins, [(4, 2.0)]);
        assert_eq!(a.models, [("Opus".into(), 2.0), ("Sonnet".into(), 1.0)]);
        assert_eq!((idle.id.as_str(), idle.spent), ("idle", 0.0));
        let week = &model.week.sessions[0];
        assert_eq!(
            (week.spent, &week.bins[..]),
            (7.0, &[(5, 4.0), (6, 3.0)][..])
        );
        let _ = fs::remove_dir_all(&state);
    }

    #[test]
    fn the_model_bins_today_by_quarter_hour_and_tab_with_each_tab_s_share_and_rate() {
        let state = temp("model");
        let now = at(12, 7);
        let today = util::ymd(&util::local_at_ms(now));
        let usage = usage_dir(&state);
        fs::write(usage.join("spend-a"), format!("{today}\t3.0000\t3\t1\t2")).unwrap();
        fs::write(usage.join("spend-b"), format!("{today}\t1.0000\t1\t2\t2")).unwrap();
        let log = [
            (at(10, 5), "a", 1.0),
            (at(10, 20), "b", 1.0),
            (at(11, 59), "a", 2.0),
        ];
        let text: String = log
            .iter()
            .map(|(ms, s, d)| format!("{}\t{s}\t{d:.4}\n", ms / 1000))
            .collect();
        fs::write(usage.join(format!("spent-{today}.tsv")), text).unwrap();
        // b's tab has closed: the tabs' file still names it.
        keep_tabs(&state, now, &[seen("b", Some(3), 3, "docs")]);
        let model = model(
            &state,
            now,
            &[seen("a", Some(7), 7, "api")],
            &Told::new(),
            None,
        );
        let day = &model.today;
        // From 9:00, four hours of the day at least, to the quarter now is in.
        assert_eq!(day.start_ms, at(9, 0));
        assert_eq!(day.bin_ms, QUARTER_MS);
        assert_eq!(day.bins.len(), 13);
        assert_eq!(day.tabs[0].key, "tab:7");
        assert_eq!(day.tabs[1].key, "closed:1:3");
        assert_eq!(day.tabs[1].name, "docs");
        assert_eq!(day.tabs[1].color.as_deref(), Some("23ef59"));
        assert_eq!(day.bins[4], vec![1.0, 0.0]);
        assert_eq!(day.bins[5], vec![0.0, 1.0]);
        assert_eq!(day.bins[11], vec![2.0, 0.0]);
        assert!((day.total - 4.0).abs() < 1e-9);
        assert!((day.tabs[0].share - 0.75).abs() < 1e-9);
        // $3 over the two hours and two minutes since 10:05.
        let rate = day.tabs[0].rate.unwrap();
        assert!((rate - 3.0 / (122.0 / 60.0)).abs() < 1e-6, "{rate}");
        // The week's last day holds today's totals.
        assert_eq!(model.week.bins.len(), 7);
        assert!((model.week.bins[6].iter().sum::<f64>() - 4.0).abs() < 1e-9);
        let _ = fs::remove_dir_all(&state);
    }

    #[test]
    fn todays_spend_splits_by_the_model_each_amount_was_logged_with() {
        let state = temp("by-model");
        let now = at(12, 7);
        let today = util::ymd(&util::local_at_ms(now));
        let usage = usage_dir(&state);
        // Nothing spent yet: no model.
        assert_eq!(
            model(&state, now, &[], &Told::new(), None).by_model,
            Vec::new()
        );
        // Session a changed model through the day; b's lines are from
        // before the log named one, so they count under the model it runs
        // now; c has neither a model logged nor a context file.
        fs::write(usage.join("spend-a"), format!("{today}\t4.0000\t4\t1\t2")).unwrap();
        fs::write(usage.join("spend-b"), format!("{today}\t1.5000\t1.5\t2\t2")).unwrap();
        fs::write(usage.join("spend-c"), format!("{today}\t0.5000\t0.5\t3\t2")).unwrap();
        log_spent(&state, &today, "a", "Fable 5.2", 3.0, at(10, 5) / 1000);
        log_spent(&state, &today, "a", "Opus 5.5", 1.0, at(11, 5) / 1000);
        log_spent(&state, &today, "b", "", 1.0, at(11, 10) / 1000);
        let context = crate::usage::sessions::context_dir(&state);
        fs::create_dir_all(&context).unwrap();
        fs::write(context.join("b"), "12\tOpus 5.5").unwrap();
        let model = model(&state, now, &[], &Told::new(), None);
        let rows: Vec<(&str, f64, i64)> = model
            .by_model
            .iter()
            .map(|m| (m.name.as_str(), m.spent, (m.share * 100.0).round() as i64))
            .collect();
        assert_eq!(
            rows,
            [
                ("Fable 5.2", 3.0, 50),
                ("Opus 5.5", 2.5, 42),
                (NO_MODEL, 0.5, 8)
            ]
        );
        // The models' sum is the day's.
        assert!((model.today.total - 6.0).abs() < 1e-9);
        // The plain list names each after the limits, passed over by the
        // cursor.
        let base = vec![
            Item::new("spent", "Spent today $6.00"),
            Item::new("limit:five_hour", "5-hour limit 10% used"),
            Item::new("requests", "Requests today 0"),
        ];
        let rows = items(base, &model);
        assert_eq!(rows[2].id, "model:Fable 5.2");
        assert_eq!(rows[2].title, "Fable 5.2 $3.00");
        assert_eq!(rows[2].detail, "50% of today's spend");
        assert!(is_still(&rows[2]));
        let _ = fs::remove_dir_all(&state);
    }

    #[test]
    fn a_window_claude_code_starts_reporting_is_a_limit_named_from_its_key() {
        let state = temp("windows");
        let now = util::now_secs();
        fs::write(
            usage_dir(&state).join("limits"),
            serde_json::json!({
                "seven_day_fable": { "used_percentage": 61, "resets_at": now + 4 * 86400 },
                "five_hour": { "used_percentage": 20, "resets_at": now + 3 * 3600 },
                "seven_day": { "used_percentage": 30, "resets_at": now + 4 * 86400 },
                "note": "not a window",
            })
            .to_string(),
        )
        .unwrap();
        let limits = limits(&state, now);
        let names: Vec<(&str, &str)> = limits
            .iter()
            .map(|l| (l.key.as_str(), l.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("five_hour", "5-hour"),
                ("seven_day", "Week"),
                ("seven_day_fable", "Week (Fable)")
            ]
        );
        // Its pace is a week's, as the window it is named after.
        assert!((limits[2].pace.unwrap() - 61.0 * 7.0 / 3.0).abs() < 1e-6);
        let _ = fs::remove_dir_all(&state);
    }

    #[test]
    fn a_spend_limit_says_what_is_spent_of_it_and_only_while_claude_code_reports_one() {
        let state = temp("spend-limit");
        let now = util::now_secs();
        let write = |limits: Value| {
            fs::write(usage_dir(&state).join("limits"), limits.to_string()).unwrap()
        };
        let spend = |limits: &[Limit]| {
            limits
                .iter()
                .find(|l| l.key == "spend_limit")
                .map(|l| (l.name.clone(), l.used, l.detail.clone(), l.pace))
        };
        write(serde_json::json!({
            "seven_day": { "used_percentage": 30, "resets_at": now + 86400 },
            "spend_limit": {
                "used_percentage": 62.8,
                "resets_at": now + 9 * 86400,
                "used_usd": 314.12,
                "limit_usd": 500,
                "period": "monthly"
            },
        }));
        assert_eq!(
            spend(&limits(&state, now)),
            Some((
                "Spend".to_string(),
                62.8,
                Some("$314.12 of $500 a month".to_string()),
                None
            ))
        );
        // The dollars may be missing, or the limit alone.
        write(serde_json::json!({
            "spend_limit": { "used_percentage": 40, "resets_at": now + 86400, "used_usd": 12.5 },
        }));
        assert_eq!(
            spend(&limits(&state, now)).and_then(|s| s.2),
            Some("$12.50 spent".to_string())
        );
        write(serde_json::json!({
            "spend_limit": { "used_percentage": 40, "resets_at": now + 86400 },
        }));
        assert_eq!(spend(&limits(&state, now)).map(|s| s.2), Some(None));
        // With none reported, there is no spend limit.
        write(serde_json::json!({
            "seven_day": { "used_percentage": 30, "resets_at": now + 86400 },
        }));
        assert_eq!(spend(&limits(&state, now)), None);
        let _ = fs::remove_dir_all(&state);
    }

    #[test]
    fn an_earlier_session_of_a_tab_still_open_counts_as_that_tab() {
        let state = temp("earlier");
        let now = at(12, 7);
        let today = util::ymd(&util::local_at_ms(now));
        let usage = usage_dir(&state);
        fs::write(usage.join("spend-old"), format!("{today}\t1.0000\t1\t1\t2")).unwrap();
        fs::write(usage.join("spend-new"), format!("{today}\t2.0000\t2\t2\t2")).unwrap();
        // The tab ran "old" first, then "new", and is still open.
        keep_tabs(&state, now, &[seen("old", Some(7), 7, "api")]);
        let model = model(
            &state,
            now,
            &[seen("new", Some(7), 7, "api")],
            &Told::new(),
            None,
        );
        let tabs = &model.today.tabs;
        assert_eq!(tabs.len(), 1, "{tabs:?}");
        assert_eq!(tabs[0].key, "tab:7");
        assert!((tabs[0].spent - 3.0).abs() < 1e-9);
        // Its Claude has ended and the tab, renamed, stays open: still
        // that tab; a tab of another server with the same id isn't.
        keep_tabs(&state, now, &[seen("new", Some(7), 7, "api")]);
        let model = super::model(
            &state,
            now,
            &[seen("", Some(7), 7, "renamed")],
            &Told::new(),
            None,
        );
        assert_eq!(model.today.tabs.len(), 1, "{:?}", model.today.tabs);
        assert_eq!(model.today.tabs[0].name, "renamed");
        let other = TabSeen {
            server: 2,
            ..seen("", Some(7), 7, "api")
        };
        let model = super::model(&state, now, &[other], &Told::new(), None);
        assert!(model.today.tabs.iter().all(|t| t.tab.is_none()));
        // Closed, its two sessions under two names are one tab, its latest.
        let model = super::model(&state, now, &[], &Told::new(), None);
        let tabs = &model.today.tabs;
        assert_eq!(tabs.len(), 1, "{tabs:?}");
        assert_eq!(tabs[0].key, "closed:1:7");
        // Renamed while no Claude runs in it, then closed: its new name.
        keep_tabs(&state, now, &[seen("", Some(7), 7, "renamed")]);
        let model = super::model(&state, now, &[], &Told::new(), None);
        assert_eq!(model.today.tabs[0].name, "renamed");
        let _ = fs::remove_dir_all(&state);
    }

    #[test]
    fn the_view_lists_the_total_and_the_limits_before_the_tabs() {
        let model = Model {
            today: SpanSpend {
                tabs: vec![TabSpend {
                    key: "tab:1".into(),
                    tab: Some(1),
                    index: 1,
                    name: "api".into(),
                    spent: 1.0,
                    share: 1.0,
                    ..TabSpend::default()
                }],
                ..SpanSpend::default()
            },
            ..Model::default()
        };
        let base = vec![
            Item::new("spent", "Spent today $1.00"),
            Item::new("limit:five_hour", "5-hour limit 10% used"),
            Item::new("requests", "Requests today 0"),
        ];
        let ids: Vec<String> = items(base, &model).into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["spent", "limit:five_hour", "tab:tab:1", "requests"]);
    }

    #[test]
    fn a_service_named_in_another_case_this_week_is_not_listed_twice() {
        let service = |name: &str| crate::requests::ServiceCount {
            service: name.into(),
            total: 2,
            protocols: Default::default(),
            by_time: vec![0; 24],
            sources: Default::default(),
        };
        let day = |name: &str| crate::requests::Tally {
            total: 2,
            services: vec![service(name)],
            ..Default::default()
        };
        let model = Model {
            requests: Some((day("github"), day("GitHub"))),
            ..Model::default()
        };
        let mut base = vec![Item::new("spent", "Spent today $1.00")];
        base.extend(crate::usage::sessions::request_items(&day("github")));
        let ids: Vec<String> = items(base, &model)
            .into_iter()
            .map(|i| i.id)
            .filter(|id| id.starts_with("requests:") && id != "requests:uncounted")
            .collect();
        assert_eq!(ids, ["requests:github"]);
    }

    #[test]
    fn a_window_s_pace_is_where_it_ends_up_and_none_in_its_first_minutes() {
        let now = 1_000_000;
        // Two of five hours gone, 20% used: 50% by the reset.
        let pace_now = pace(20.0, 5 * 3600, now + 3 * 3600, now).unwrap();
        assert!((pace_now - 50.0).abs() < 1e-9);
        assert_eq!(pace(5.0, 5 * 3600, now + 5 * 3600 - 600, now), None);
    }

    #[test]
    fn the_tabs_file_is_written_only_when_a_session_or_its_tab_changes() {
        let state = temp("tabs");
        let now = util::now_ms();
        keep_tabs(&state, now, &[seen("a", Some(1), 1, "api")]);
        // A line the file never holds marks it: a rewrite would drop it.
        let file = tabs_file(&state);
        let mut text = fs::read_to_string(&file).unwrap();
        text.push_str("mark\n");
        fs::write(&file, &text).unwrap();
        keep_tabs(&state, now, &[seen("a", Some(1), 1, "api")]);
        assert!(fs::read_to_string(&file).unwrap().contains("mark"));
        keep_tabs(&state, now, &[seen("a", Some(1), 1, "api v2")]);
        let kept = read_tabs(&state);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1.name, "api v2");
        let _ = fs::remove_dir_all(&state);
    }
}
