//! The feeds: plugins that bring in things from outside the workspace,
//! from any service with an API. A feed gives a list of items, which
//! mission control shows as a view of its own and the sidebar, if its
//! manifest or its options ask, as a short list under the tabs.
//!
//! A feed speaks the plugin API (`switchboard_plugin_api::feed`), as every
//! plugin does: the built-in ones in this process (`github`,
//! `github_plugin.rs`), and an executable of yours,
//! `~/.config/switchboard/sidebar-plugins/<name>`, in any language, through
//! `Exec`, this process's stand-in for it. An executable is run on its
//! interval, given its options as JSON on stdin and the protocol in its
//! environment, and prints its feed as JSON on stdout (`feed::read`). Every
//! run is off the server's task, and one that takes over `TIMEOUT` is
//! given up on (an executable killed); one that fails keeps the items the
//! last good one gave, with its error's first line shown above them.
//!
//! Only feeds named in `~/.config/switchboard/sidebar.json`'s `plugins` are
//! loaded, each given what the config holds under its name as its options
//! (`true` for none, `false` to leave it out; `title`, `intervalSeconds`
//! and `sidebar` there win over the feed's own). A name is looked for among
//! your executables first, then among the built-in ones.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::{Map, Value};
use switchboard_plugin_api::feed::{self, Feed};
use switchboard_plugin_api::{self as api, Manifest, PROTOCOL_VERSION};
use tokio::io::AsyncWriteExt;

use crate::items::{Item, State, Target, ViewData};

/// How long a run may take.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// How often a plugin runs when neither it nor its options say.
pub const INTERVAL: u64 = 300;
/// Output past this is cut off, as the daemon's `maxBuffer` did.
const MAX_OUTPUT: usize = 16 * 1024 * 1024;

/// Where a feed comes from.
#[derive(Clone)]
pub enum Source {
    /// An executable of yours.
    Exec(PathBuf),
    /// One built in.
    Builtin(&'static dyn api::Plugin),
}

impl Source {
    fn named(&self) -> String {
        match self {
            Source::Exec(path) => path.display().to_string(),
            Source::Builtin(plugin) => format!("built-in {}", plugin.manifest().name),
        }
    }
}

impl PartialEq for Source {
    fn eq(&self, other: &Source) -> bool {
        self.named() == other.named()
    }
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.named())
    }
}

/// The built-in feeds.
const BUILT_IN: &[&dyn api::Plugin] = &[&super::github_plugin::GitHub];

impl Source {
    /// The plugin it is: a built-in one, or the stand-in for an executable.
    pub fn plugin(&self, name: &str) -> Arc<dyn api::Plugin> {
        match self {
            Source::Exec(path) => Arc::new(Exec {
                name: name.to_string(),
                path: path.clone(),
            }),
            Source::Builtin(builtin) => Arc::new(Builtin(*builtin)),
        }
    }
}

/// A built-in feed, held as any other plugin is.
struct Builtin(&'static dyn api::Plugin);

impl api::Plugin for Builtin {
    fn manifest(&self) -> Manifest {
        self.0.manifest()
    }

    fn feed(&self, view: &str, options: &Value) -> Result<Feed, String> {
        self.0.feed(view, options)
    }
}

/// The stand-in for an executable feed: one view, named after it, none of
/// it in the sidebar unless it or its options say.
pub struct Exec {
    name: String,
    path: PathBuf,
}

impl api::Plugin for Exec {
    fn manifest(&self) -> Manifest {
        Manifest::new(&self.name, "").view(&self.name, &self.name, 0)
    }

    fn feed(&self, _view: &str, options: &Value) -> Result<Feed, String> {
        wait_for(run_exec(&self.path, options, TIMEOUT)).map_err(|e| format!("{e:#}"))
    }
}

/// One loaded feed and what it last gave.
#[derive(Clone, Debug)]
pub struct Plugin {
    pub name: String,
    pub source: Source,
    pub title: String,
    pub interval: Duration,
    /// Items shown in the sidebar (0: none).
    pub sidebar: usize,
    pub options: Value,
    /// Whether the config set the title, interval or sidebar count, which
    /// then win over what the plugin prints.
    set_title: bool,
    set_interval: bool,
    set_sidebar: bool,
    pub items: Vec<Item>,
    pub loaded: bool,
    pub error: Option<String>,
    pub fetching: bool,
    pub fetched_at: Option<Instant>,
    /// When its last run ended, in milliseconds since the epoch.
    pub at: Option<i64>,
}

impl Plugin {
    /// Whether its next run is due.
    pub fn due(&self, now: Instant) -> bool {
        !self.fetching
            && self
                .fetched_at
                .is_none_or(|at| now.duration_since(at) >= self.interval)
    }

    /// Its view.
    pub fn view(&self) -> ViewData {
        ViewData {
            items: self.items.clone(),
            error: self.error.clone(),
            at: self.at,
            ..ViewData::default()
        }
    }

    /// Takes in a run's answer: new items, or the error kept beside the
    /// items it had.
    pub fn answered(&mut self, result: Result<Feed, String>, now: Instant, at: i64) {
        match result {
            Ok(out) => {
                self.items = out.items.into_iter().map(item_of).collect();
                self.error = None;
                if let Some(t) = out.title.filter(|_| !self.set_title) {
                    self.title = t;
                }
                if let Some(s) = out.sidebar.filter(|_| !self.set_sidebar) {
                    self.sidebar = s;
                }
                if let Some(i) = out.interval_seconds.filter(|_| !self.set_interval) {
                    self.interval = Duration::from_secs(i.max(1));
                }
            }
            Err(e) => self.error = Some(e.lines().next().unwrap_or("").to_string()),
        }
        self.loaded = true;
        self.fetching = false;
        self.fetched_at = Some(now);
        self.at = Some(at);
    }
}

/// A feed's item as the views hold one.
fn item_of(f: feed::Item) -> Item {
    let state = match f.state {
        feed::State::Attention => State::Attention,
        feed::State::Active => State::Active,
        feed::State::Idle => State::Idle,
    };
    let mut item = Item::new(f.id, f.title)
        .state(state)
        .detail(f.detail)
        .data(f.data);
    if let Some(url) = f.url {
        item.target = Target::Url(url);
    }
    item.time = f.time;
    item
}

/// Whether a name may be a plugin's: no path in it.
fn good_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The feeds sidebar.json names, from `user_dir`, else built in, and what
/// couldn't be loaded, in words for the server's log.
pub fn load(config: &Value, user_dir: &Path) -> (Vec<Plugin>, Vec<String>) {
    let mut plugins = Vec::new();
    let mut problems = Vec::new();
    let Some(named) = config.get("plugins").and_then(Value::as_object) else {
        return (plugins, problems);
    };
    for (name, options) in named {
        if !good_name(name) || *options == Value::Bool(false) {
            continue;
        }
        let own = user_dir.join(name);
        let source = if is_executable(&own) {
            Source::Exec(own)
        } else if let Some(builtin) = BUILT_IN.iter().find(|p| p.manifest().name == *name) {
            Source::Builtin(*builtin)
        } else {
            problems.push(format!(
                "plugin {name}: no executable {name} in {}, and none built in",
                crate::paths::tilde(user_dir)
            ));
            continue;
        };
        let options = match options {
            Value::Object(map) => Value::Object(map.clone()),
            _ => Value::Object(Map::new()),
        };
        // What its manifest says of its view, which its options win over.
        let manifest = source.plugin(name).manifest();
        let view = manifest.views.first();
        let title = options.get("title").and_then(Value::as_str);
        let interval = options.get("intervalSeconds").and_then(Value::as_u64);
        let sidebar = options.get("sidebar").and_then(Value::as_u64);
        plugins.push(Plugin {
            name: name.clone(),
            title: title
                .map(str::to_string)
                .or(view.map(|v| v.title.clone()))
                .unwrap_or_else(|| name.clone()),
            interval: Duration::from_secs(
                interval
                    .or(view.and_then(|v| v.interval_seconds))
                    .unwrap_or(INTERVAL)
                    .max(1),
            ),
            sidebar: sidebar.map_or_else(
                || view.map_or(0, |v| manifest.sidebar_rows(&v.id)),
                |s| s as usize,
            ),
            set_title: title.is_some(),
            set_interval: interval.is_some(),
            set_sidebar: sidebar.is_some(),
            source,
            options,
            items: Vec::new(),
            loaded: false,
            error: None,
            fetching: false,
            fetched_at: None,
            at: None,
        });
    }
    (plugins, problems)
}

/// Runs an executable feed: its options on stdin, its output read as its
/// feed, killed after `timeout`. Never through a shell.
pub async fn run_exec(path: &Path, options: &Value, timeout: Duration) -> Result<Feed> {
    let mut child = tokio::process::Command::new(path)
        .env(feed::PROTOCOL_ENV, PROTOCOL_VERSION.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| anyhow!("couldn't start {}: {e}", crate::paths::tilde(path)))?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = crate::util::json_compact(options);
        // A plugin that exits without reading its options is not an error.
        let _ = stdin.write_all(input.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }
    let output = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| anyhow!("it took over {}s", timeout.as_secs()))??;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first = stderr
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        let how = match output.status.code() {
            Some(code) => format!("it exited {code}"),
            None => "it was killed".to_string(),
        };
        return Err(if first.is_empty() {
            anyhow!("{how}")
        } else {
            anyhow!("{how}: {first}")
        });
    }
    let stdout = &output.stdout[..output.stdout.len().min(MAX_OUTPUT)];
    // Output that doesn't read says why in its own words; one of a newer
    // protocol says so.
    feed::read(&String::from_utf8_lossy(stdout)).map_err(|e| match e {
        api::Refused::Unreadable(why) => anyhow!(why),
        newer => anyhow!("{newer}"),
    })
}

/// Runs `future` to its end from a feed's blocking thread: on the runtime
/// the thread belongs to, so a feed shares the server's HTTPS client, else
/// on one of its own.
pub fn wait_for<F: std::future::Future>(future: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.block_on(future),
        Err(_) => crate::util::block_on(future),
    }
}

/// Runs a feed, whichever kind, off the server's task.
pub async fn run(name: String, source: Source, options: Value) -> Result<Feed, String> {
    let plugin = source.plugin(&name);
    tokio::task::spawn_blocking(move || plugin.feed(&name, &options))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sb-plugins-{name}-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A plugin of the test's own, written as the stand-ins are, so running
    /// it at once never finds it busy.
    fn script(dir: &Path, name: &str, body: &str) {
        crate::stand_in::install(&dir.join(name), &format!("#!/bin/sh\n{body}\n"));
    }

    #[test]
    fn only_named_plugins_load_and_a_bad_name_or_a_missing_one_doesnt() {
        let dir = temp("load");
        script(&dir, "demo", "cat");
        std::fs::write(dir.join("plain"), "not executable").unwrap();
        let config = json!({ "plugins": {
            "demo": { "word": "hello", "sidebar": 2 },
            "../evil": {},
            "missing": {},
            "plain": true,
            "github": true,
            "off": false,
        } });
        let (plugins, problems) = load(&config, &dir);
        assert_eq!(
            plugins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["demo", "github"]
        );
        assert_eq!(plugins[0].source, Source::Exec(dir.join("demo")));
        assert_eq!(plugins[0].sidebar, 2);
        assert_eq!(plugins[0].options, json!({ "word": "hello", "sidebar": 2 }));
        assert_eq!(
            plugins[1].source,
            Source::Builtin(&super::super::github_plugin::GitHub)
        );
        assert_eq!(plugins[1].title, "Pull requests");
        assert!(problems.iter().any(|p| p.contains("missing")));
        assert!(
            problems.iter().any(|p| p.contains("plain")),
            "a file that isn't executable isn't run"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plugins_items_are_read_and_kept_when_a_later_run_fails() {
        let dir = temp("run");
        // Its options arrive on stdin; the first run answers, the next fails.
        script(
            &dir,
            "demo",
            r#"read options
if [ -e "$(dirname "$0")/ran" ]; then echo "service down" >&2; echo stack >&2; exit 3; fi
touch "$(dirname "$0")/ran"
word=$(printf '%s' "$options" | sed 's/.*"word":"\([^"]*\)".*/\1/')
printf '{"title":"Demo","sidebar":2,"items":[{"id":1,"title":"first %s","state":"attention"},{"id":2,"title":"second","state":"idle","url":"https://example.com/2"}]}' "$word""#,
        );
        let (mut plugins, _) = load(&json!({ "plugins": { "demo": { "word": "hello" } } }), &dir);
        let plugin = &mut plugins[0];
        assert!(plugin.due(Instant::now()));
        let first = crate::util::block_on(run(
            plugin.name.clone(),
            plugin.source.clone(),
            plugin.options.clone(),
        ));
        plugin.answered(first, Instant::now(), 1);
        assert_eq!(plugin.items[0].title, "first hello");
        assert_eq!(plugin.items[0].id, "1");
        assert_eq!(plugin.items[0].state, State::Attention);
        assert_eq!(
            plugin.items[1].target,
            Target::Url("https://example.com/2".into())
        );
        assert_eq!(plugin.title, "Demo");
        assert_eq!(plugin.sidebar, 2);
        assert!(!plugin.due(Instant::now()), "not again before its interval");
        let second = crate::util::block_on(run(
            plugin.name.clone(),
            plugin.source.clone(),
            plugin.options.clone(),
        ));
        plugin.answered(second, Instant::now(), 2);
        assert_eq!(plugin.error.as_deref(), Some("it exited 3: service down"));
        assert_eq!(plugin.items.len(), 2, "the items it had are kept");
        let view = plugin.view();
        assert_eq!(view.error.as_deref(), Some("it exited 3: service down"));
        assert_eq!(view.at, Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plugin_that_takes_too_long_is_given_up_on() {
        let dir = temp("slow");
        script(&dir, "slow", "sleep 5");
        let started = Instant::now();
        let result = crate::util::block_on(run_exec(
            &dir.join("slow"),
            &json!({}),
            Duration::from_millis(200),
        ));
        assert!(result.unwrap_err().to_string().contains("took over"));
        assert!(started.elapsed() < Duration::from_secs(4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_web_link_opens() {
        let out = feed::read(
            r#"[{"title":"a","url":"file:///x"},{"title":"b","url":"https://x.example/b"}]"#,
        )
        .unwrap();
        let items: Vec<Item> = out.items.into_iter().map(item_of).collect();
        assert_eq!(items[0].target, Target::None);
        assert_eq!(items[1].target, Target::Url("https://x.example/b".into()));
    }
}
