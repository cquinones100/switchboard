//! Switchboard's plugin API: everything a plugin and the workspace say to
//! each other, as plain serde types with a version. A plugin, in
//! Switchboard, is anything that speaks it.
//!
//! A plugin is built without the workspace: it depends on this crate (and
//! on `switchboard-ui` to draw), never on `switchboard`, so the compiler
//! holds the boundary. There are two kinds, by what they bring:
//!
//! - An app, which runs in a pane: the diff (`switchboard-diff`) and the
//!   notes app (`switchboard-notes`), which `switchboard` loads in its own
//!   process through `Plugin`, and which also run alone in any terminal
//!   with no server, answering for the workspace themselves.
//! - A feed, which brings in items from outside for a view of mission
//!   control and a block of the sidebar (`feed`): the built-in `github`
//!   feed, and an executable of yours in `~/.config/switchboard/
//!   sidebar-plugins/`, in any language, run in a process of its own.
//!
//! What crosses:
//!
//! - `Manifest`: what a plugin says of itself: its name, the protocol it
//!   was built for, and what it brings: its commands, its keys, its
//!   palette's commands, its views, its blocks in the sidebar and each
//!   setting it reads with its default.
//! - `Event`: what the workspace tells a plugin has happened.
//! - `Action` and `Answer`: what a plugin asks of the workspace, grouped by
//!   capability (`ask`), and what comes back. `Host` is whoever answers:
//!   the workspace, or the plugin's own stand-in when it runs alone
//!   (`sdk::AloneHost`).
//! - `Plugin`: a plugin loaded in the workspace's own process.
//! - `feed::Feed`: what a feed gives.
//! - `Folders`: where a plugin keeps its state and its cache.
//! - `release`: a release of Switchboard or of an app that ships apart
//!   from it, checked and put in place (the `release` feature).
//! - `sdk`: the few helpers a plugin and the workspace both need (the home,
//!   a file written whole, a command's output).
//!
//! Every type reads and writes as JSON, so a plugin in a process of its own
//! says the same things over a pipe or a socket that one in process says by
//! a call. A message between two programs is wrapped with the protocol's
//! version (`Message`): each side refuses one from a newer protocol than its
//! own rather than misreading it (`Refused::Newer`), and a workspace refuses
//! to load a plugin built for a newer protocol (`Manifest::check`).
//!
//! The rule a plugin keeps: a plugin that runs an existing app (git, an
//! editor, a pager) gives it its settings as it starts it, by flags or
//! environment, and never edits that app's own config files.

pub mod feed;
#[cfg(feature = "release")]
pub mod release;
pub mod removed;
pub mod sdk;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The protocol these types are. Bumped when a type changes in a way an
/// older reader would misread; a field added with a default is not one.
pub const PROTOCOL_VERSION: u32 = 2;

/// Why something from the other side wasn't taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It is of a newer protocol than this build's.
    Newer { theirs: u32, ours: u32 },
    /// It doesn't read as what was expected.
    Unreadable(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Newer { theirs, ours } => write!(
                f,
                "it speaks version {theirs} of the plugin protocol and this build version {ours}: update Switchboard"
            ),
            Refused::Unreadable(why) => write!(f, "it doesn't read as the plugin protocol: {why}"),
        }
    }
}

impl std::error::Error for Refused {}

/// Something said between a plugin and the workspace in two processes: the
/// protocol's version, then what is said.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message<T> {
    pub protocol: u32,
    pub body: T,
}

impl<T: Serialize + DeserializeOwned> Message<T> {
    pub fn new(body: T) -> Message<T> {
        Message {
            protocol: PROTOCOL_VERSION,
            body,
        }
    }

    /// As one line of JSON.
    pub fn write(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// What a line of JSON says, refused when it is of a newer protocol:
    /// the version is read before the rest, which a newer protocol may
    /// have changed the shape of.
    pub fn read(text: &str) -> Result<T, Refused> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| Refused::Unreadable(e.to_string()))?;
        let theirs = value
            .get("protocol")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| Refused::Unreadable("it names no protocol version".into()))?;
        if theirs > PROTOCOL_VERSION {
            return Err(Refused::Newer {
                theirs,
                ours: PROTOCOL_VERSION,
            });
        }
        let message: Message<T> =
            serde_json::from_value(value).map_err(|e| Refused::Unreadable(e.to_string()))?;
        Ok(message.body)
    }
}

/// Where a plugin's setting is one to change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// In the workspace and in the plugin alone.
    #[default]
    Both,
    /// Only in the workspace: it is about a tab, a pane or the server.
    Workspace,
    /// Only in the plugin alone, where the workspace has a setting of its
    /// own for the same thing.
    Alone,
}

/// A setting a plugin reads: what it is while you haven't set it, and how
/// whoever shows the plugin's settings names it (the workspace's Settings,
/// or the plugin's own view of them when it runs alone), so both say the
/// same of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    pub default: Value,
    /// Its name and what it does, on and off.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub scope: Scope,
}

impl Setting {
    pub fn new(key: &str, default: impl Into<Value>) -> Setting {
        Setting {
            key: key.to_string(),
            default: default.into(),
            label: String::new(),
            description: String::new(),
            scope: Scope::Both,
        }
    }

    /// With its name and what it does.
    pub fn said(mut self, label: &str, description: &str) -> Setting {
        self.label = label.to_string();
        self.description = description.to_string();
        self
    }

    /// Shown only there.
    pub fn only(mut self, scope: Scope) -> Setting {
        self.scope = scope;
        self
    }
}

/// What a plugin says of itself: its name and protocol, and everything it
/// brings to the workspace. Each list reads as empty from a manifest
/// written without it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// The protocol it was built for.
    pub protocol: u32,
    /// Its name, which its folders are named after.
    pub name: String,
    pub version: String,
    /// The `switchboard <command>`s it is run by.
    #[serde(default)]
    pub commands: Vec<Command>,
    /// The keys of the workspace's that open it.
    #[serde(default)]
    pub keys: Vec<Key>,
    /// The commands it brings to the workspace's palette and keys.json.
    #[serde(default)]
    pub palette: Vec<PaletteCommand>,
    /// The views of mission control it fills.
    #[serde(default)]
    pub views: Vec<View>,
    /// What of its views the sidebar shows.
    #[serde(default)]
    pub sidebar: Vec<Block>,
    /// Every setting of its own it reads.
    #[serde(default)]
    pub settings: Vec<Setting>,
}

/// A `switchboard <name>` command a plugin is run by, and what it does, as
/// `switchboard help` says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    pub about: String,
}

/// A key the workspace binds by default to open a plugin, by its notation
/// (`M-d`), and what it does, as the palette says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub key: String,
    pub about: String,
}

/// A command of the workspace's palette, by its name as keys.json binds
/// it: what it does and more on it, its tags (`#github` and `#linear`
/// taking it out while that service is off), the key bound to it by
/// default in the root table and in the prefix table, when the palette
/// lists it, when it runs inside mission control rather than closing it
/// first, whether it reads the mission control view in front rather than
/// the pane under it, the former names keys.json may still bind it by, and,
/// for one of an app's own listed while the app is in front
/// (`When::InFront`), the app's key for it (`r`), which no table of the
/// workspace's binds.
/// A name ending in `:` is a prefix: the command takes whatever follows it
/// (`mission-plugin:` for each plugin's view, found at run time).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaletteCommand {
    pub name: String,
    pub about: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub prefix_key: Option<String>,
    #[serde(default = "When::always")]
    pub listed: When,
    #[serde(default = "When::never")]
    pub in_mission: When,
    #[serde(default)]
    pub reads_view: bool,
    #[serde(default)]
    pub formerly: Vec<String>,
    #[serde(default)]
    pub in_app_key: Option<String>,
}

/// When something holds, read each time it is asked: always, never, while
/// every setting named is on, while mission control shows the view with
/// this slug, or while the app named (`pr-view`, `ticket-view`) is the pane
/// in front, which M-p asks the app about as it opens, listing what it
/// offers first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Always,
    Never,
    Settings(Vec<String>),
    View(String),
    InFront(String),
}

impl When {
    fn always() -> When {
        When::Always
    }

    fn never() -> When {
        When::Never
    }

    /// While every setting named is on.
    pub fn on(settings: &[&str]) -> When {
        When::Settings(settings.iter().map(|s| s.to_string()).collect())
    }
}

/// A view of mission control a plugin fills: its ID, which its items are
/// asked for by, its title, and how often its items are asked for while
/// nothing else says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub interval_seconds: Option<u64>,
}

/// A block of the sidebar under the tabs: the first `rows` items of the
/// view `view`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub view: String,
    pub rows: usize,
}

impl Manifest {
    /// A plugin's manifest of this protocol, bringing nothing yet.
    pub fn new(name: &str, version: &str) -> Manifest {
        Manifest {
            protocol: PROTOCOL_VERSION,
            name: name.into(),
            version: version.into(),
            commands: Vec::new(),
            keys: Vec::new(),
            palette: Vec::new(),
            views: Vec::new(),
            sidebar: Vec::new(),
            settings: Vec::new(),
        }
    }

    /// With a command it is run by.
    pub fn command(mut self, name: &str, about: &str) -> Manifest {
        self.commands.push(Command {
            name: name.into(),
            about: about.into(),
        });
        self
    }

    /// With a key that opens it.
    pub fn key(mut self, key: &str, about: &str) -> Manifest {
        self.keys.push(Key {
            key: key.into(),
            about: about.into(),
        });
        self
    }

    /// With a command of the palette's, and the key bound to it by default
    /// in the root table; the methods after it say the rest of it.
    pub fn palette(
        mut self,
        name: &str,
        about: &str,
        detail: &str,
        tags: &[&str],
        key: Option<&str>,
    ) -> Manifest {
        self.palette.push(PaletteCommand {
            name: name.into(),
            about: about.into(),
            detail: detail.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            key: key.map(str::to_string),
            prefix_key: None,
            listed: When::Always,
            in_mission: When::Never,
            reads_view: false,
            formerly: Vec::new(),
            in_app_key: None,
        });
        self
    }

    /// The palette command added last, changed by `change`.
    fn last(mut self, change: impl FnOnce(&mut PaletteCommand)) -> Manifest {
        if let Some(command) = self.palette.last_mut() {
            change(command);
        }
        self
    }

    /// Bound by default to this key in the prefix table too.
    pub fn prefix_key(self, key: &str) -> Manifest {
        self.last(|c| c.prefix_key = Some(key.into()))
    }

    /// Listed in the palette only when this holds.
    pub fn listed(self, when: When) -> Manifest {
        self.last(|c| c.listed = when)
    }

    /// Run inside mission control when this holds.
    pub fn in_mission(self, when: When) -> Manifest {
        self.last(|c| c.in_mission = when)
    }

    /// Reading the mission control view in front, when one is.
    pub fn reads_view(self) -> Manifest {
        self.last(|c| c.reads_view = true)
    }

    /// One of an app's own, listed only while the app named is in front,
    /// with the app's key for it, if any.
    pub fn in_front(self, app: &str, key: Option<&str>) -> Manifest {
        self.last(|c| {
            c.listed = When::InFront(app.into());
            c.in_app_key = key.map(str::to_string);
        })
    }

    /// Bound by these former names too.
    pub fn formerly(self, names: &[&str]) -> Manifest {
        self.last(|c| c.formerly.extend(names.iter().map(|n| n.to_string())))
    }

    /// With a view it fills, and the first `rows` of it in the sidebar
    /// (none with 0).
    pub fn view(mut self, id: &str, title: &str, rows: usize) -> Manifest {
        self.views.push(View {
            id: id.into(),
            title: title.into(),
            interval_seconds: None,
        });
        if rows > 0 {
            self.sidebar.push(Block {
                view: id.into(),
                rows,
            });
        }
        self
    }

    /// With the settings it reads.
    pub fn settings(mut self, settings: Vec<Setting>) -> Manifest {
        self.settings = settings;
        self
    }

    /// Whether this build can load the plugin: not one built for a newer
    /// protocol.
    pub fn check(&self) -> Result<(), Refused> {
        if self.protocol > PROTOCOL_VERSION {
            return Err(Refused::Newer {
                theirs: self.protocol,
                ours: PROTOCOL_VERSION,
            });
        }
        Ok(())
    }

    /// What one of its settings is while nobody has set it.
    pub fn default_of(&self, key: &str) -> Option<Value> {
        self.settings
            .iter()
            .find(|s| s.key == key)
            .map(|s| s.default.clone())
    }

    /// How many of `view`'s items the sidebar shows.
    pub fn sidebar_rows(&self, view: &str) -> usize {
        self.sidebar
            .iter()
            .find(|b| b.view == view)
            .map_or(0, |b| b.rows)
    }
}

/// What the workspace tells a plugin has happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// A tab's branch has a commit the plugin hasn't been told of: the
    /// repository's top, and the tab's plan note ("" for none), a path in
    /// the notes directory.
    Commit { dir: PathBuf, plan: String },
}

/// What a plugin asks of the workspace, grouped by the capability it
/// needs (`ask`): the settings it reads, what it has the workspace do, the
/// terminal it draws in, the desktop, the code in a directory, the request
/// audit, the Claude it starts and the work the workspace keeps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "capability", rename_all = "snake_case")]
pub enum Action {
    Settings(ask::Settings),
    Workspace(ask::Workspace),
    Terminal(ask::Terminal),
    Desktop(ask::Desktop),
    Code(ask::Code),
    Audit(ask::Audit),
    Claude(ask::Claude),
    Work(ask::Work),
}

/// Each capability's asks, as `Action` groups them.
pub mod ask {
    use std::path::PathBuf;

    use serde::{Deserialize, Serialize};

    /// The settings the plugin reads.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    pub enum Settings {
        /// One setting's value now. `Answer::Value`.
        Value { key: String },
        /// Each of these settings' values as the settings are now, in their
        /// order, for a plugin that runs long enough to see one change.
        /// `Answer::Values`.
        Values { keys: Vec<String> },
    }

    /// The workspace the plugin runs in, and its pane there.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    pub enum Workspace {
        /// Where the plugin keeps its state and its cache.
        /// `Answer::Folders`.
        Folders,
        /// Whether the plugin runs in a pane of a running workspace.
        /// `Answer::Flag`.
        InPane,
        /// A command of the workspace's server (`say`, `split`,
        /// `select-pane`, `show`), from the plugin's pane. `Answer::Ran`,
        /// or `Answer::None` with no workspace to ask.
        Command { args: Vec<String> },
        /// What the plugin's pane was loading is ready, `what` naming it
        /// ("Diff"): the workspace marks the pane's tab as needing you, and
        /// says so in a notification, while that tab isn't in front.
        /// `Answer::Done`, or `Answer::None` with no workspace to tell.
        Ready { what: String },
        /// What the cursor is on in the plugin's pane, as a reference for
        /// the tab's Claude (`Here`), which the workspace keeps on the pane
        /// for `M-c` to paste; `None` when it is on nothing it can name.
        /// Kept without waiting on the workspace, unless `wait`, as the
        /// plugin takes it off before it gives its pane back.
        /// `Answer::Done`, or `Answer::None` with no workspace to keep it.
        Here {
            here: Option<super::Here>,
            #[serde(default)]
            wait: bool,
        },
        /// What the workspace's M-p wants of the plugin in its pane since
        /// the last ask, without waiting. `Answer::Wanted`, with none when
        /// nothing is wanted or there is no workspace.
        Wanted,
        /// The commands M-p lists for the plugin's pane where it is now, in
        /// answer to `Wanted::Palette`. `Answer::Done`, or `Answer::None`
        /// with no workspace to tell.
        Offers { commands: Vec<super::Offered> },
    }

    /// The terminal the plugin draws in.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    pub enum Terminal {
        /// What the terminal is given, as words: `pictures` when a picture
        /// the plugin places is drawn, `round` when the rounded ends of a
        /// chip are. `Answer::Text`, or `Answer::None` with nobody to say,
        /// when neither is drawn.
        Draws,
        /// What the plugin writes to its terminal to place the PNG at
        /// `png`, `cols` by `rows` cells, where its placeholder cells of
        /// `id` are. `Answer::Text`.
        Picture {
            id: u32,
            cols: u16,
            rows: u16,
            png: PathBuf,
        },
        /// What takes a picture placed by `Picture` back. `Answer::Text`.
        PictureGone { id: u32 },
        /// The mouse pointer's shape over the plugin's pane, by its CSS
        /// cursor name (`pointer` the hand, `default` the arrow, `text` the
        /// beam, `ew-resize`, `ns-resize`), which the workspace shows there
        /// in the beam's place while the mouse is over the pane; `None`
        /// gives the pane its beam back. `Answer::Done`, or `Answer::None`
        /// with no workspace to show it, when the plugin sets its
        /// terminal's pointer itself.
        Pointer { shape: Option<String> },
    }

    /// The desktop: its clipboard, its viewer and its browser.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    pub enum Desktop {
        /// Text put on the desktop's clipboard. `Answer::Done`.
        Copy { text: String },
        /// The text on the desktop's clipboard. `Answer::Text`, or
        /// `Answer::None` with none, or no way to read it.
        Paste,
        /// The picture on the desktop's clipboard written to `file` as a
        /// PNG. `Answer::Flag`, on when it was.
        PasteImage { file: PathBuf },
        /// A file shown in the desktop's viewer (Quick Look).
        /// `Answer::Done`, or `Answer::None` when it couldn't be.
        Preview { file: PathBuf },
        /// The words that say where a link is going while its browser comes
        /// to the front, for the plugin to show. `Answer::Text`, or
        /// `Answer::None` while you have turned them off.
        LinkWords { url: String },
        /// A link opened in the browser the workspace gives its site,
        /// waited on until the browser is in front with `watched`.
        /// `Answer::Flag`, on when the browser was seen to come to the
        /// front; `Answer::Text`, why it couldn't be opened; `Answer::None`
        /// with nothing to open links.
        OpenLink { url: String, watched: bool },
    }

    /// The code in a directory: its pull request and whose it is.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    pub enum Code {
        /// The pull request the branch in `dir` has on GitHub.
        /// `Answer::Pr`, or `Answer::None` with no PR, or none known.
        Pr { dir: PathBuf },
        /// The number of the pull request the worktree at `dir` was opened
        /// to review, which its folder carries. `Answer::Number`, or
        /// `Answer::None` for any other directory.
        ReviewedPr { dir: PathBuf },
        /// Whether `dir` holds code someone else wrote that you haven't
        /// trusted, where nothing of its own may run or be loaded.
        /// `Answer::Flag`.
        Untrusted { dir: PathBuf },
        /// Whether `dir` is code the workspace checked and found to be
        /// yours or trusted: not someone else's PR, and every commit its
        /// branch has beyond the default branch yours, or the directory
        /// listed in trusted-dirs, as for starting Claude on a branch.
        /// `Answer::Flag`; a host that doesn't answer (the plugin alone)
        /// is taken to say no.
        Trusted { dir: PathBuf },
    }

    /// The workspace's request audit.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    pub enum Audit {
        /// A request the plugin makes of a service outside the computer.
        /// `Answer::Done`.
        Request {
            service: String,
            protocol: String,
            source: String,
        },
        /// A fetch from a git remote of the repository at `dir`, counted
        /// under the remote's host. `Answer::Done`.
        Fetch {
            dir: PathBuf,
            remote: String,
            source: String,
        },
    }

    /// A Claude the plugin starts for itself.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    pub enum Claude {
        /// The environment of a Claude the plugin starts for itself
        /// (`claude -p`), so the workspace's own hooks and instructions
        /// don't ride along. `Answer::Env`.
        Headless,
        /// The tab's plan note as context for what the plugin sends
        /// Claude, while you have turned that on: `plan` a path in the
        /// notes directory, or `None` for the note of the tab the plugin
        /// runs in. `Answer::Text`, or `Answer::None`.
        Plan { plan: Option<String> },
        /// `text` sent to the Claude of the plugin's tab, which takes the
        /// focus, and its place back where the plugin stands in it, a draft
        /// in its prompt kept. `Answer::Done`, `Answer::Text` with why it
        /// wasn't sent, or `Answer::None` with no workspace.
        Send { text: String },
    }

    /// The work the workspace keeps: notes' checklist items and the
    /// branches started for them.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    pub enum Work {
        /// The checklist item the branch in `dir` was started for.
        /// `Answer::Value`, `{"note": <the note's ID, or null>, "item":
        /// <its first line>}`, or `Answer::None`.
        ItemClaim { dir: PathBuf },
        /// The items the workspace works next by itself. `Answer::Value`,
        /// `{"note": <the note's ID>, "items": [<first line>...]}`, or
        /// `Answer::None` while it works none.
        Queued,
        /// Whether work can be started on the item at `line` (from 1) of a
        /// note's `text`. `Answer::Done`, or `Answer::Text`, why not, to
        /// say after "that line ".
        Item { text: String, line: usize },
    }
}

/// What the cursor is on in a plugin's pane, as the tab's Claude is handed
/// it (`ask::Workspace::Here`): the checkout its paths are in, what it is
/// in ("In the diff of x against main, chapter 2 \"Title\": its claim"),
/// and the places, one a line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Here {
    pub dir: PathBuf,
    pub about: String,
    pub places: Vec<Place>,
}

/// What the workspace's M-p wants of a plugin in front: the commands it
/// lists for where the plugin is now (answered with `Workspace::Offers`),
/// or one of them, by its words, run as its key or menu entry would.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "wants", rename_all = "snake_case")]
pub enum Wanted {
    Palette,
    Run { words: String },
}

/// A command a plugin in front offers M-p: its words, its key in the
/// plugin ("" for none, as for a menu entry) and a tag saying what it is
/// about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    pub words: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub tag: String,
}

/// A place of a `Here`: a file, its lines when it is more than the file
/// alone (the first and the last, from 1), where it is read from when the
/// working tree doesn't hold it as shown (`rev`: a commit, `HEAD`, or ""
/// for the index, as git names them before `:<path>`), the definition the
/// lines are in and the name under the cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: String,
    #[serde(default)]
    pub lines: Option<(usize, usize)>,
    #[serde(default)]
    pub rev: Option<String>,
    #[serde(default)]
    pub within: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

impl Here {
    /// The reference as Claude's prompt is given it, for a Claude working
    /// in `claude_dir`: what it is in on a line, then each place on a line
    /// of its own, the working tree's as an `@path:line` mention, any
    /// other as `<rev>:<path>:<line>`, the checkout before each path when
    /// it isn't Claude's directory. Ends with a line break, so what is
    /// typed after it starts a line of its own.
    pub fn text(&self, claude_dir: Option<&Path>) -> String {
        let own = claude_dir.is_some_and(|c| {
            c == self.dir
                || std::fs::canonicalize(c)
                    .ok()
                    .zip(std::fs::canonicalize(&self.dir).ok())
                    .is_some_and(|(a, b)| a == b)
        });
        let mut lines: Vec<String> = Vec::new();
        if !self.about.is_empty() {
            lines.push(self.about.clone());
        }
        for place in &self.places {
            let at = match place.lines {
                Some((first, last)) if last > first => format!(":{first}-{last}"),
                Some((first, _)) => format!(":{first}"),
                None => String::new(),
            };
            let path = if own {
                place.path.clone()
            } else {
                self.dir.join(&place.path).display().to_string()
            };
            let mut line = match &place.rev {
                None => format!("@{path}{at}"),
                Some(rev) if own => format!("{rev}:{path}{at}"),
                // git names a revision's file from the repository's top.
                Some(rev) => format!("{rev}:{}{at} (in {})", place.path, self.dir.display()),
            };
            if let Some(within) = &place.within {
                line.push_str(&format!(" in {within}"));
            }
            if let Some(name) = place
                .name
                .as_ref()
                .filter(|n| place.within.as_ref() != Some(n))
            {
                let sep = if place.within.is_some() { "," } else { "" };
                line.push_str(&format!("{sep} on {name}"));
            }
            lines.push(line);
        }
        let mut text = lines.join("\n");
        text.push('\n');
        text
    }
}

/// Where a plugin keeps what it writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    /// What must last: what it has done, and for which commit.
    pub state: PathBuf,
    /// What it can make again.
    pub cache: PathBuf,
}

impl Folders {
    /// A plugin's own folders by its name, for one the workspace keeps no
    /// older place for: `plugins/<name>` under the workspace's state and
    /// cache folders.
    pub fn of(name: &str, state: &Path, cache: &Path) -> Folders {
        Folders {
            state: state.join("plugins").join(name),
            cache: cache.join("plugins").join(name),
        }
    }
}

/// A pull request, as far as a plugin is told: the branch it goes into, its
/// number, and the branch it is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pr {
    pub base: String,
    pub number: u64,
    pub head: String,
}

/// What a headless Claude's environment needs changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Env {
    pub set: Vec<(String, String)>,
    pub remove: Vec<String>,
}

/// What the workspace answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    /// Nothing to say: no such setting, no PR, no workspace to ask.
    None,
    Done,
    Value {
        value: Value,
    },
    /// Several values in the order asked, `null` for one not known.
    Values {
        values: Vec<Option<Value>>,
    },
    Text {
        text: String,
    },
    Flag {
        on: bool,
    },
    Number {
        number: u64,
    },
    Pr {
        pr: Pr,
    },
    Folders {
        folders: Folders,
    },
    Env {
        env: Env,
    },
    /// A server command's exit code, what it printed and what it said
    /// went wrong.
    Ran {
        code: i32,
        out: String,
        err: String,
    },
    Wanted {
        wanted: Option<Wanted>,
    },
}

/// Whoever answers a plugin: the workspace, or the plugin's own stand-in
/// when it runs alone. The one thing to implement is `ask`; the rest read
/// its answers.
pub trait Host: Send + Sync {
    fn ask(&self, action: Action) -> Answer;

    /// One setting's value now.
    fn setting(&self, key: &str) -> Option<Value> {
        match self.ask(Action::Settings(ask::Settings::Value { key: key.into() })) {
            Answer::Value { value } => Some(value),
            _ => None,
        }
    }

    /// Whether an on/off setting is on. One that isn't listed counts as on.
    fn is_on(&self, key: &str) -> bool {
        self.setting(key) != Some(Value::Bool(false))
    }

    fn folders(&self) -> Option<Folders> {
        match self.ask(Action::Workspace(ask::Workspace::Folders)) {
            Answer::Folders { folders } => Some(folders),
            _ => None,
        }
    }

    fn in_pane(&self) -> bool {
        self.ask(Action::Workspace(ask::Workspace::InPane)) == Answer::Flag { on: true }
    }

    /// Runs a server command: its code, what it printed, what it said went
    /// wrong; `None` with no workspace.
    fn command(&self, args: &[&str]) -> Option<(i32, String, String)> {
        let args = args.iter().map(|a| a.to_string()).collect();
        match self.ask(Action::Workspace(ask::Workspace::Command { args })) {
            Answer::Ran { code, out, err } => Some((code, out, err)),
            _ => None,
        }
    }

    fn copy(&self, text: &str) {
        self.ask(Action::Desktop(ask::Desktop::Copy { text: text.into() }));
    }

    fn pr(&self, dir: &Path) -> Option<Pr> {
        match self.ask(Action::Code(ask::Code::Pr { dir: dir.into() })) {
            Answer::Pr { pr } => Some(pr),
            _ => None,
        }
    }

    fn reviewed_pr(&self, dir: &Path) -> Option<u64> {
        match self.ask(Action::Code(ask::Code::ReviewedPr { dir: dir.into() })) {
            Answer::Number { number } => Some(number),
            _ => None,
        }
    }

    /// Whether `dir` holds someone else's code. A host that doesn't say
    /// is taken to say it does.
    fn untrusted(&self, dir: &Path) -> bool {
        self.ask(Action::Code(ask::Code::Untrusted { dir: dir.into() }))
            != Answer::Flag { on: false }
    }

    /// Whether `dir` is code the workspace checked and found trusted. A
    /// host that doesn't say (the plugin alone) is taken to say no.
    fn trusted(&self, dir: &Path) -> bool {
        self.ask(Action::Code(ask::Code::Trusted { dir: dir.into() })) == Answer::Flag { on: true }
    }

    fn count_request(&self, service: &str, protocol: &str, source: &str) {
        self.ask(Action::Audit(ask::Audit::Request {
            service: service.into(),
            protocol: protocol.into(),
            source: source.into(),
        }));
    }

    fn count_fetch(&self, dir: &Path, remote: &str, source: &str) {
        self.ask(Action::Audit(ask::Audit::Fetch {
            dir: dir.into(),
            remote: remote.into(),
            source: source.into(),
        }));
    }

    fn headless_claude(&self) -> Env {
        match self.ask(Action::Claude(ask::Claude::Headless)) {
            Answer::Env { env } => env,
            _ => Env::default(),
        }
    }

    /// The plan note's text as context, "" for none.
    fn plan(&self, plan: Option<&str>) -> String {
        let plan = plan.map(str::to_string);
        match self.ask(Action::Claude(ask::Claude::Plan { plan })) {
            Answer::Text { text } => text,
            _ => String::new(),
        }
    }

    /// Sends `text` to the tab's Claude and goes to it; else why not.
    fn send_to_claude(&self, text: &str) -> Result<(), String> {
        let text = text.to_string();
        match self.ask(Action::Claude(ask::Claude::Send { text })) {
            Answer::Done => Ok(()),
            Answer::Text { text } => Err(text),
            _ => Err("No workspace to send it to Claude in.".into()),
        }
    }

    /// Each of these settings as they are now, in their order.
    fn settings(&self, keys: &[&str]) -> Vec<Option<Value>> {
        let asked = keys.iter().map(|k| k.to_string()).collect();
        match self.ask(Action::Settings(ask::Settings::Values { keys: asked })) {
            Answer::Values { values } if values.len() == keys.len() => values,
            _ => keys.iter().map(|key| self.setting(key)).collect(),
        }
    }

    /// Names the pointer's shape over the plugin's pane (none: the beam
    /// again); whether a workspace took it.
    fn pointer(&self, shape: Option<&str>) -> bool {
        let shape = shape.map(str::to_string);
        self.ask(Action::Terminal(ask::Terminal::Pointer { shape })) == Answer::Done
    }

    /// Says what the cursor is on in the plugin's pane (`None`: nothing it
    /// can name), waiting until it is kept with `wait`; whether a
    /// workspace keeps it.
    fn here(&self, here: Option<Here>, wait: bool) -> bool {
        self.ask(Action::Workspace(ask::Workspace::Here { here, wait })) == Answer::Done
    }

    /// What M-p wants of the plugin in its pane, if anything.
    fn wanted(&self) -> Option<Wanted> {
        match self.ask(Action::Workspace(ask::Workspace::Wanted)) {
            Answer::Wanted { wanted } => wanted,
            _ => None,
        }
    }

    /// The commands M-p lists for the plugin's pane where it is now.
    fn offer(&self, commands: Vec<Offered>) {
        self.ask(Action::Workspace(ask::Workspace::Offers { commands }));
    }

    /// Says what the plugin's pane was loading (`what`) is ready.
    fn ready(&self, what: &str) {
        self.ask(Action::Workspace(ask::Workspace::Ready {
            what: what.into(),
        }));
    }

    fn paste(&self) -> Option<String> {
        match self.ask(Action::Desktop(ask::Desktop::Paste)) {
            Answer::Text { text } => Some(text),
            _ => None,
        }
    }

    fn paste_image(&self, file: &Path) -> bool {
        self.ask(Action::Desktop(ask::Desktop::PasteImage {
            file: file.into(),
        })) == Answer::Flag { on: true }
    }

    fn preview(&self, file: &Path) -> bool {
        self.ask(Action::Desktop(ask::Desktop::Preview { file: file.into() })) == Answer::Done
    }

    fn link_words(&self, url: &str) -> Option<String> {
        match self.ask(Action::Desktop(ask::Desktop::LinkWords { url: url.into() })) {
            Answer::Text { text } => Some(text),
            _ => None,
        }
    }

    /// Opens a link: whether its browser was seen to come to the front,
    /// or why it couldn't be opened.
    fn open_link(&self, url: &str, watched: bool) -> Result<bool, String> {
        let url = url.to_string();
        match self.ask(Action::Desktop(ask::Desktop::OpenLink { url, watched })) {
            Answer::Flag { on } => Ok(on),
            Answer::Text { text } => Err(text),
            _ => Err("nothing here opens a link".into()),
        }
    }

    /// Whether the terminal is given `what` (`pictures`, `round`).
    fn draws(&self, what: &str) -> bool {
        match self.ask(Action::Terminal(ask::Terminal::Draws)) {
            Answer::Text { text } => text.split_whitespace().any(|w| w == what),
            _ => false,
        }
    }

    /// What places a PNG by its path, "" with nobody to say.
    fn picture(&self, id: u32, cols: u16, rows: u16, png: &Path) -> String {
        let png = png.to_path_buf();
        match self.ask(Action::Terminal(ask::Terminal::Picture {
            id,
            cols,
            rows,
            png,
        })) {
            Answer::Text { text } => text,
            _ => String::new(),
        }
    }

    fn picture_gone(&self, id: u32) -> String {
        match self.ask(Action::Terminal(ask::Terminal::PictureGone { id })) {
            Answer::Text { text } => text,
            _ => String::new(),
        }
    }

    /// The note's ID (when the claim has one) and the item the branch in
    /// `dir` was started for.
    fn item_claim(&self, dir: &Path) -> Option<(Option<String>, String)> {
        match self.ask(Action::Work(ask::Work::ItemClaim { dir: dir.into() })) {
            Answer::Value { value } => Some((
                value["note"].as_str().map(str::to_string),
                value["item"].as_str()?.to_string(),
            )),
            _ => None,
        }
    }

    /// The note's ID and the items worked next, none while none are.
    fn queued(&self) -> Option<(String, Vec<String>)> {
        match self.ask(Action::Work(ask::Work::Queued)) {
            Answer::Value { value } => Some((
                value["note"].as_str()?.to_string(),
                value["items"]
                    .as_array()?
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_string))
                    .collect(),
            )),
            _ => None,
        }
    }

    /// Why work can't be started on a note's line, `None` when it can. A
    /// host that doesn't say starts none.
    fn item_refused(&self, text: &str, line: usize) -> Option<String> {
        let text = text.to_string();
        match self.ask(Action::Work(ask::Work::Item { text, line })) {
            Answer::Done => None,
            Answer::Text { text } => Some(text),
            _ => Some("can't be started here".into()),
        }
    }
}

/// A plugin as the workspace holds it: one loaded in the workspace's own
/// process, or the workspace's stand-in for one that runs in a process of
/// its own. Each does what its manifest says it brings: an app runs its
/// program (`run`) and takes events (`on`), a feed gives its views' items
/// (`feed`); what it doesn't bring keeps its default.
pub trait Plugin: Send + Sync {
    fn manifest(&self) -> Manifest;

    /// Runs its program on this terminal, as `program` with `args`, until
    /// it ends.
    fn run(&self, program: &str, _args: Vec<String>, _host: Arc<dyn Host>) -> ExitCode {
        eprintln!("{program}: {} has no program to run", self.manifest().name);
        ExitCode::FAILURE
    }

    /// Takes an event. `Err` says why what it does about the event
    /// couldn't be done, for the workspace to try again later.
    fn on(&self, _event: Event, _host: Arc<dyn Host>) -> Result<(), String> {
        Ok(())
    }

    /// The items of its view `view`, given the options you set for it.
    /// Blocks until they are read, so off the workspace's task. `Err` says
    /// why they couldn't be.
    fn feed(&self, view: &str, _options: &Value) -> Result<feed::Feed, String> {
        Err(format!("{} has no view {view}", self.manifest().name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_reference_mentions_the_working_tree_s_lines_and_names_any_other_source() {
        let here = Here {
            dir: "/code/app".into(),
            about: "In the diff of x against main, chapter 2 \"Hand over\": It pastes".into(),
            places: vec![
                Place {
                    path: "src/a.rs".into(),
                    lines: Some((840, 840)),
                    within: Some("focus_claude".into()),
                    name: Some("runs_claude".into()),
                    ..Place::default()
                },
                Place {
                    path: "src/b.rs".into(),
                    lines: Some((3, 9)),
                    rev: Some("1a2b3c".into()),
                    ..Place::default()
                },
                Place {
                    path: "README.md".into(),
                    ..Place::default()
                },
            ],
        };
        assert_eq!(
            here.text(Some(Path::new("/code/app"))),
            "In the diff of x against main, chapter 2 \"Hand over\": It pastes\n\
             @src/a.rs:840 in focus_claude, on runs_claude\n\
             1a2b3c:src/b.rs:3-9\n\
             @README.md\n"
        );
        // From another directory, the checkout before each path.
        let text = here.text(Some(Path::new("/elsewhere")));
        assert!(text.contains("@/code/app/src/a.rs:840 in"), "{text}");
        assert!(
            text.contains("1a2b3c:src/b.rs:3-9 (in /code/app)\n"),
            "{text}"
        );
        // The index's side, and a name that is the definition itself.
        let index = Here {
            dir: "/code/app".into(),
            about: String::new(),
            places: vec![Place {
                path: "src/a.rs".into(),
                lines: Some((5, 5)),
                rev: Some(String::new()),
                within: Some("f".into()),
                name: Some("f".into()),
            }],
        };
        assert_eq!(
            index.text(Some(Path::new("/code/app"))),
            ":src/a.rs:5 in f\n"
        );
        round(Action::Workspace(ask::Workspace::Here {
            here: Some(here),
            wait: false,
        }));
    }

    fn round<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: T) {
        let text = Message::new(value).write();
        let back: Message<T> = serde_json::from_str(&text).unwrap();
        assert_eq!(Message::<T>::read(&text).as_ref(), Ok(&back.body), "{text}");
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
    }

    #[test]
    fn every_type_goes_round_as_json() {
        round(
            Manifest::new("diff", "0.1.0")
                .command("diff", "The branch's changes")
                .key("M-d", "Show the branch's changes")
                .palette(
                    "diff",
                    "Show the branch's changes",
                    "",
                    &["git"],
                    Some("M-d"),
                )
                .prefix_key("d")
                .listed(When::on(&["github"]))
                .in_mission(When::View("prs".into()))
                .reads_view()
                .formerly(&["show-diff"])
                .view("github", "Pull requests", 3)
                .settings(vec![
                    Setting::new("diff_story", true),
                    Setting::new("share", "75"),
                ]),
        );
        round(Event::Commit {
            dir: "/repo".into(),
            plan: "Plans/Plan - x.md".into(),
        });
        for action in [
            Action::Settings(ask::Settings::Value {
                key: "diff_story".into(),
            }),
            Action::Workspace(ask::Workspace::Folders),
            Action::Workspace(ask::Workspace::InPane),
            Action::Workspace(ask::Workspace::Command {
                args: vec!["say".into(), "--".into(), "hello".into()],
            }),
            Action::Desktop(ask::Desktop::Copy {
                text: "a\nb".into(),
            }),
            Action::Code(ask::Code::Pr {
                dir: "/repo".into(),
            }),
            Action::Code(ask::Code::ReviewedPr {
                dir: "/repo".into(),
            }),
            Action::Code(ask::Code::Untrusted {
                dir: "/repo".into(),
            }),
            Action::Code(ask::Code::Trusted {
                dir: "/repo".into(),
            }),
            Action::Audit(ask::Audit::Request {
                service: "Anthropic".into(),
                protocol: "claude -p".into(),
                source: "diff story".into(),
            }),
            Action::Audit(ask::Audit::Fetch {
                dir: "/repo".into(),
                remote: "origin".into(),
                source: "fetch base".into(),
            }),
            Action::Claude(ask::Claude::Headless),
            Action::Claude(ask::Claude::Plan { plan: None }),
            Action::Claude(ask::Claude::Plan {
                plan: Some("Plans/Plan - x.md".into()),
            }),
            Action::Claude(ask::Claude::Send {
                text: "/behavior-diff".into(),
            }),
            Action::Settings(ask::Settings::Values {
                keys: vec!["notes_relative_numbers".into()],
            }),
            Action::Desktop(ask::Desktop::Paste),
            Action::Desktop(ask::Desktop::PasteImage {
                file: "/n/a.png".into(),
            }),
            Action::Desktop(ask::Desktop::Preview {
                file: "/n/a.png".into(),
            }),
            Action::Desktop(ask::Desktop::LinkWords {
                url: "https://rfc.example/1".into(),
            }),
            Action::Desktop(ask::Desktop::OpenLink {
                url: "https://rfc.example/1".into(),
                watched: true,
            }),
            Action::Terminal(ask::Terminal::Draws),
            Action::Terminal(ask::Terminal::Picture {
                id: 7,
                cols: 10,
                rows: 3,
                png: "/n/a.png".into(),
            }),
            Action::Terminal(ask::Terminal::PictureGone { id: 7 }),
            Action::Work(ask::Work::ItemClaim {
                dir: "/repo".into(),
            }),
            Action::Work(ask::Work::Queued),
            Action::Work(ask::Work::Item {
                text: "- [ ] one".into(),
                line: 1,
            }),
        ] {
            round(action);
        }
        for answer in [
            Answer::None,
            Answer::Done,
            Answer::Value { value: json!("75") },
            Answer::Values {
                values: vec![Some(json!(true)), None],
            },
            Answer::Text {
                text: "main".into(),
            },
            Answer::Flag { on: true },
            Answer::Number { number: 12345 },
            Answer::Pr {
                pr: Pr {
                    base: "main".into(),
                    number: 12345,
                    head: "feature".into(),
                },
            },
            Answer::Folders {
                folders: Folders::of("diff", Path::new("/s"), Path::new("/c")),
            },
            Answer::Env {
                env: Env {
                    set: vec![("A".into(), "b".into())],
                    remove: vec!["C".into()],
                },
            },
            Answer::Ran {
                code: 1,
                out: "o".into(),
                err: "e".into(),
            },
        ] {
            round(answer);
        }
    }

    #[test]
    fn what_is_said_reads_as_the_json_it_is_documented_as() {
        assert_eq!(
            serde_json::to_value(Message::new(Action::Settings(ask::Settings::Value {
                key: "theme".into()
            })))
            .unwrap(),
            json!({"protocol": 2, "body": {"capability": "settings", "ask": "value", "key": "theme"}})
        );
        assert_eq!(
            serde_json::to_value(Answer::Flag { on: false }).unwrap(),
            json!({"answer": "flag", "on": false})
        );
        assert_eq!(
            serde_json::to_value(Event::Commit {
                dir: "/r".into(),
                plan: String::new()
            })
            .unwrap(),
            json!({"event": "commit", "dir": "/r", "plan": ""})
        );
    }

    #[test]
    fn a_newer_protocol_is_refused_before_it_is_read() {
        let newer = PROTOCOL_VERSION + 1;
        // Its body is of a shape this build doesn't know: still refused as
        // newer, not as unreadable.
        let text = format!(r#"{{"protocol":{newer},"body":{{"ask":"something new","n":1}}}}"#);
        assert_eq!(
            Message::<Action>::read(&text),
            Err(Refused::Newer {
                theirs: newer,
                ours: PROTOCOL_VERSION
            })
        );
        // This build's own is read, and an older one's of the same shape.
        assert_eq!(
            Message::<Action>::read(
                r#"{"protocol":2,"body":{"capability":"workspace","ask":"folders"}}"#
            ),
            Ok(Action::Workspace(ask::Workspace::Folders))
        );
        assert_eq!(
            Message::<Action>::read(
                r#"{"protocol":0,"body":{"capability":"workspace","ask":"in_pane"}}"#
            ),
            Ok(Action::Workspace(ask::Workspace::InPane))
        );
        for unreadable in [
            "not json",
            r#"{"body":{"capability":"workspace","ask":"folders"}}"#,
            r#"{"protocol":2,"body":{"capability":"workspace","ask":"nope"}}"#,
            r#"{"protocol":1,"body":{"ask":"folders"}}"#,
        ] {
            assert!(
                matches!(
                    Message::<Action>::read(unreadable),
                    Err(Refused::Unreadable(_))
                ),
                "{unreadable}"
            );
        }

        let mut manifest = Manifest::new("diff", "0.1.0");
        assert_eq!(manifest.check(), Ok(()));
        manifest.protocol = newer;
        assert_eq!(
            manifest.check(),
            Err(Refused::Newer {
                theirs: newer,
                ours: PROTOCOL_VERSION
            })
        );
        // A manifest written before its lists were still reads.
        let old: Manifest =
            serde_json::from_str(r#"{"protocol":1,"name":"x","version":"1"}"#).unwrap();
        assert!(old.settings.is_empty() && old.commands.is_empty() && old.sidebar.is_empty());
        assert!(old.palette.is_empty());
        // A palette command written with its name and words alone.
        let bare: PaletteCommand = serde_json::from_str(r#"{"name":"x","about":"y"}"#).unwrap();
        assert_eq!((bare.listed, bare.in_mission), (When::Always, When::Never));
    }

    #[test]
    fn a_host_s_answers_are_read_and_one_that_says_nothing_is_safe() {
        struct Quiet;
        impl Host for Quiet {
            fn ask(&self, _: Action) -> Answer {
                Answer::None
            }
        }
        let quiet = Quiet;
        assert_eq!(quiet.setting("x"), None);
        assert!(quiet.is_on("x"), "one not listed counts as on");
        assert!(!quiet.in_pane());
        assert_eq!(quiet.pr(Path::new("/r")), None);
        assert_eq!(quiet.reviewed_pr(Path::new("/r")), None);
        assert!(
            quiet.untrusted(Path::new("/r")),
            "not said: taken as untrusted"
        );
        assert_eq!(quiet.plan(None), "");
        assert_eq!(quiet.headless_claude(), Env::default());
        assert!(quiet.send_to_claude("/behavior-diff").is_err());
        assert_eq!(quiet.command(&["say", "x"]), None);
        assert_eq!(quiet.settings(&["x", "y"]), vec![None, None]);
        assert_eq!(quiet.paste(), None);
        assert!(!quiet.paste_image(Path::new("/n/a.png")));
        assert!(!quiet.preview(Path::new("/n/a.png")));
        assert_eq!(quiet.link_words("https://rfc.example/1"), None);
        assert!(quiet.open_link("https://rfc.example/1", false).is_err());
        assert!(!quiet.draws("pictures"));
        assert_eq!(quiet.picture(7, 10, 3, Path::new("/n/a.png")), "");
        assert_eq!(quiet.item_claim(Path::new("/r")), None);
        assert_eq!(quiet.queued(), None);
        assert!(
            quiet.item_refused("- [ ] one", 1).is_some(),
            "not said: no work is started"
        );
    }
}
