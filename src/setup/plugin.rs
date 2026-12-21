//! The `plugin` part: Switchboard's skills, hooks and instructions as a
//! Claude Code plugin, `~/.local/share/switchboard/claude/plugin`, which the Claude
//! sessions in Switchboard's panes load and Claude elsewhere doesn't: the
//! one way Switchboard reaches Claude Code. The `claude`, `claude-md` and
//! `skills` parts take out what earlier versions put in `~/.claude`.
//!
//! The plugin is:
//!
//! - `.claude-plugin/plugin.json`: its name, `switchboard`, the build's
//!   version and a line about it;
//! - `skills/`: every skill the binary carries (`assets/skills`, compiled in
//!   by build.rs), named `/switchboard:<name>`
//!   by Claude Code, and `/<name>` too while no skill of a project's or of
//!   yours has that name;
//! - `hooks/hooks.json`: `assets/claude-settings.json`'s hooks but the tool
//!   call's (`switchboard hook <Event>`, how a tab knows its Claude's state), made
//!   from the asset here rather than kept twice, and a SessionStart hook
//!   running `switchboard claude-context`, which gives the session
//!   Switchboard's part of its instructions (src/cmd/claude_context.rs);
//!   and, under `modules`, the plugin's hooks module, `hooks/switchboard.js`
//!   (what Claude Code calls a mod, which it runs inside itself), which
//!   registers the hooks of the three files below. Claude Code runs one hooks
//!   module a plugin and refuses a second in the list, so this one imports
//!   the others, each kept in a file of its own;
//! - `hooks/statusline.js`: the statusline, whose `settings.read` hook puts
//!   the asset's statusline (`switchboard statusline`) over the settings
//!   Claude Code has merged from its files. That answer is held in memory,
//!   so the sessions that load the plugin draw Switchboard's statusline,
//!   every other Claude yours, and no file changes; Settings'
//!   `pane_statusline` off, which it asks `switchboard setting` for, has it
//!   leave the statusline alone. A Claude Switchboard starts in a pane is
//!   given the same statusline by `--settings` besides (`pane_settings`),
//!   since a managed plugin answering the settings first can pass the
//!   hook over, and the hook leaves settings that already hold it alone.
//! - `hooks/permissions.js`: the permissions (src/setup/permissions.rs),
//!   whose `tool.check` hook allows the few of the asset's `switchboard`
//!   commands Switchboard's instructions run on any turn and refuses what
//!   the repository's way to land forbids; the skills carry the rest of its rules in their
//!   `allowed-tools`;
//! - `hooks/agent.js`: the tool call's hooks (PreToolUse, PostToolUse,
//!   PostToolUseFailure), sent from Claude Code's process to the server's
//!   socket over HTTP (src/agent/http.rs) rather than a `switchboard hook`
//!   process each call, with hands-free's deny and the landing push's ask
//!   given back as Claude Code's verdict, and `switchboard hook` run as
//!   before only when the server doesn't answer HTTP.
//!
//! A plugin's own settings can't hold a statusline or permission rules
//! (Claude Code takes only `agent` from them), hence the modules; and the
//! statusline's answer for the permission rules wouldn't reach Claude
//! Code's permission check, which reads them from its files alone, so they
//! reach it through the skills and the permissions module, in no file
//! Switchboard writes. Every pane's environment names the plugin in
//! `CLAUDE_CODE_PLUGIN_DIRS` (`env_value`, src/mux/server.rs), but where
//! Claude Code's managed settings forbid it (src/setup/blocked.rs), which Claude Code
//! 2.1.280 and later load for the session as `--plugin-dir` does, beside
//! your own plugins, whoever starts it there.
//!
//! It is Switchboard's own, under `~/.local/share/switchboard`, so the part
//! is never asked about: `switchboard setup` writes it in every mode, and so
//! does the server as it starts, off its task. Each file is written whole
//! (`util::write_atomic`) and only when it differs; `.switchboard-plugin`
//! lists what was written, so a file a newer build no longer ships is
//! removed and what a skill made for itself (`npm ci`'s `node_modules`
//! beside its scripts) is kept, as the skills part kept it. plugin.json is
//! written last, so a first write cut short leaves no plugin to load.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{Report, home_tilde};
use crate::{paths, util};

/// The plugin's name, which Claude Code puts before each of its skills'
/// (`/switchboard:wt`).
pub const NAME: &str = "switchboard";

/// The variable naming the plugin directories Claude Code loads for a
/// session, `:`-separated.
pub const ENV: &str = "CLAUDE_CODE_PLUGIN_DIRS";

/// The oldest Claude Code that reads `ENV`.
pub const CLAUDE_VERSION: (u64, u64, u64) = (2, 1, 280);

/// The plugin's one hooks module, in `hooks/` beside the hooks.json that
/// lists it: Claude Code runs one a plugin, so it registers each of the
/// files' hooks below.
const ENTRY_MODULE: &str = "switchboard.js";

/// The statusline's file, beside the module that imports it.
const STATUSLINE_MODULE: &str = "statusline.js";

/// The tool call's hooks, sent from Claude Code's process rather than a
/// command each (src/agent/http.rs), beside the module that imports it.
const AGENT_MODULE: &str = "agent.js";

/// `hooks/agent.js`'s source, its `MATCHERS` filled in by `agent_module`.
const AGENT_SOURCE: &str = include_str!("agent.js");

/// The line of `AGENT_SOURCE` that `agent_module` fills in.
const AGENT_MATCHERS: &str = "const MATCHERS = {};";

/// `hooks/agent.js`, with the matchers the asset gives each tool call's
/// `switchboard hook`, so the module sends only what the asset hooks.
pub fn agent_module() -> String {
    let asset = super::claude_settings::ours();
    let mut matchers = serde_json::Map::new();
    for event in crate::agent::http::EVENTS {
        let ours = format!("switchboard hook {event}");
        let of_event: Vec<Value> = asset["hooks"][event]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|g| {
                g["hooks"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|h| h["command"].as_str() == Some(&ours)))
            })
            .map(|g| json!(g["matcher"].as_str().unwrap_or("")))
            .collect();
        matchers.insert(event.to_string(), Value::Array(of_event));
    }
    AGENT_SOURCE.replacen(
        AGENT_MATCHERS,
        &format!("const MATCHERS = {};", Value::Object(matchers)),
        1,
    )
}

/// `hooks/switchboard.js`: the plugin's hooks module, which registers the
/// statusline's hooks, the permissions' and the tool call's, each imported
/// from its file.
pub fn entry_module() -> String {
    format!(
        "// Switchboard's hooks module, written by `switchboard setup`
// (src/setup/plugin.rs). Claude Code runs one hooks module a plugin, so
// this one registers each of Switchboard's, kept in files of their own.
import {{ register as statusline }} from './{STATUSLINE_MODULE}';
import {{ register as permissions }} from './{}';
import {{ register as agent }} from './{AGENT_MODULE}';

export function register(on) {{
  statusline(on);
  permissions(on);
  agent(on);
}}
",
        super::permissions::MODULE
    )
}

/// What the SessionStart hook runs for Switchboard's instructions.
pub const CONTEXT_COMMAND: &str = "switchboard claude-context";

/// The list of what was written, at the plugin's top.
pub const LIST: &str = ".switchboard-plugin";

/// `~/.local/share/switchboard/claude/plugin`.
pub fn dir() -> PathBuf {
    paths::plugin_dir()
}

/// `hooks/hooks.json`: the asset's hooks but the tool call's, which the
/// plugin's hooks module sends (`AGENT_MODULE`), the instructions as a
/// session starts, and the module.
pub fn hooks() -> Value {
    let mut hooks = super::claude_settings::ours()["hooks"].clone();
    if let Some(events) = hooks.as_object_mut() {
        drop_sent(events);
        let start = events
            .entry("SessionStart")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(groups) = start {
            groups.push(json!({ "hooks": [{ "type": "command", "command": CONTEXT_COMMAND }] }));
        }
    }
    json!({ "hooks": hooks, "modules": [format!("./{ENTRY_MODULE}")] })
}

/// The tool call's events without Switchboard's own command for each,
/// which the hooks module sends instead; anything else the asset hooks on
/// them stays.
fn drop_sent(events: &mut serde_json::Map<String, Value>) {
    for event in crate::agent::http::EVENTS {
        let ours = format!("switchboard hook {event}");
        let Some(Value::Array(groups)) = events.get_mut(event) else {
            continue;
        };
        for group in groups.iter_mut() {
            if let Some(Value::Array(actions)) = group.get_mut("hooks") {
                actions.retain(|a| a["command"].as_str() != Some(ours.as_str()));
            }
        }
        groups.retain(|g| g["hooks"].as_array().is_some_and(|a| !a.is_empty()));
        if groups.is_empty() {
            events.shift_remove(event);
        }
    }
}

/// `.claude-plugin/plugin.json`.
pub fn manifest() -> Value {
    json!({
        "name": NAME,
        "description": "Switchboard's skills, the hooks that tell the workspace what each Claude is doing, its statusline, its permissions and its instructions, for Claude in Switchboard's panes",
        "version": env!("CARGO_PKG_VERSION"),
    })
}

/// `hooks/statusline.js`: the module that layers the asset's statusline
/// over the settings Claude Code merged from its files, read after every
/// hook beneath it has answered (`next`). A read of one file as it stands
/// (`e.source`) is left as it came, so it is the file's own, and so are
/// settings that already hold it, from `pane_settings`' flag.
pub fn statusline_module() -> String {
    let statusline = super::claude_settings::ours()["statusLine"].clone();
    format!(
        "// Switchboard's statusline in its panes, written by `switchboard setup`
// (src/setup/plugin.rs). Claude Code takes a statusline from its settings
// alone, so this puts Switchboard's over the settings it merged from its
// files, in memory: no file changes, and only the sessions that load this
// plugin, the ones in Switchboard's panes, draw it.
const statusLine = {};

// Settings' pane_statusline ('Switchboard's statusline in its panes'), as
// Switchboard reads it: off leaves the statusline alone, so the panes draw
// yours too. Asked as Claude Code reads its settings, not as it draws.
async function wanted($) {{
  try {{
    const {{ exitCode, stdout }} = await $.process.run(
      ['switchboard', 'setting', 'pane_statusline'],
      {{ timeoutMs: 5000 }},
    );
    return !(exitCode === 0 && stdout.trim() === 'off');
  }} catch {{
    return true;
  }}
}}

export function register(on) {{
  on('settings.read', async ($, e, next) => {{
    const read = await next(e);
    if (e.source || !read || !('value' in read)) return read;
    // A Claude Switchboard started in a pane has it already, from its
    // `--settings` (`pane_settings` in src/setup/plugin.rs), so it is drawn
    // once and no process is started to ask.
    if (!statusLine) return read;
    if (read.value?.statusLine?.command === statusLine.command) return read;
    if (!(await wanted($))) return read;
    return {{ value: {{ ...read.value, statusLine }} }};
  }});
}}
",
        serde_json::to_string(&statusline).unwrap_or_else(|_| "null".into())
    )
}

/// The settings a Claude Switchboard starts in one of its panes is given
/// with `--settings`: `given` (Claude Code takes one such flag, so a start
/// passing its own, as `wt`'s, has the statusline merged into it) with the
/// asset's statusline, while Settings' `pane_statusline` is on. The flag
/// reaches Claude whatever plugin answers its settings first, which a
/// managed one (Claude Code's `cc-plugin-sec-default`) may do, passing
/// `settings.read` on past the plugin's hook; the hook stays for a Claude
/// started some other way. Outside a pane, or with the setting off,
/// `given` as it came.
pub fn pane_settings(given: Option<String>) -> Option<String> {
    let wanted = crate::mux::socket::in_pane() && statusline_wanted();
    if !wanted {
        return given;
    }
    with_statusline(given)
}

/// Whether a Claude in a pane is given Switchboard's statusline: Settings'
/// `pane_statusline`, as the plugin's hook reads it, where the panes load
/// the plugin (`blocked::panes_load_plugin`, the managed settings' small
/// file, as the server decides for every pane it starts), so a Claude that
/// loads no plugin keeps your own; `claude-plugin-dirs`, which also
/// withholds the plugin for an earlier version's hooks, asks that itself.
pub fn statusline_wanted() -> bool {
    crate::settings::is_on(crate::settings::Key::PANE_STATUSLINE)
        && super::blocked::panes_load_plugin()
}

/// `given` (Claude Code's settings as JSON, `None` for none) with the
/// asset's statusline in it; settings that aren't a JSON object (a file's
/// path) as they came.
pub fn with_statusline(given: Option<String>) -> Option<String> {
    // An asset with no statusline (a checkout's, being edited) adds none.
    let ours = super::claude_settings::ours()["statusLine"].clone();
    if !ours.is_object() {
        return given;
    }
    let mut settings = match given {
        None => json!({}),
        Some(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value @ Value::Object(_)) => value,
            _ => return Some(text),
        },
    };
    settings["statusLine"] = ours;
    Some(settings.to_string())
}

/// `args` for a Claude started in a pane, with `pane_settings` in their
/// one `--settings`: merged into the one they pass, else a flag of its own
/// before them.
pub fn with_pane_settings(args: Vec<String>) -> Vec<String> {
    // A command of its own, off the server's task, so it reads ~/.claude
    // for an earlier version's hooks as `claude-plugin-dirs` does.
    let wanted = crate::mux::socket::in_pane()
        && statusline_wanted()
        && names_plugin_now()
        && !super::claude_settings::has_hooks();
    settings_args(args, wanted)
}

/// Whether `CLAUDE_CODE_PLUGIN_DIRS` as this process has it names
/// Switchboard's plugin: a start that keeps the shell's directories, as a
/// command run in a pane does, passes the statusline only then, so a shell
/// whose rc took the plugin out gets none of it.
pub fn names_plugin_now() -> bool {
    names_plugin(
        std::env::var(ENV).ok().as_deref(),
        &crate::paths::plugin_dir(),
        &crate::paths::home(),
    )
}

/// Whether `current`, the variable's value, names `plugin`.
pub fn names_plugin(current: Option<&str>, plugin: &Path, home: &Path) -> bool {
    current
        .unwrap_or_default()
        .split(':')
        .any(|p| !p.is_empty() && names(p, plugin, home))
}

/// Claude Code's subcommands, which start no session of the kind that
/// draws a statusline: a start whose first argument is one is left as it
/// came (`settings_args`, and the `claude` function `wt`'s init prints).
pub const CLAUDE_SUBCOMMANDS: &[&str] = &[
    "agents",
    "attach",
    "auth",
    "auto-mode",
    "doctor",
    "gateway",
    "import",
    "install",
    "logs",
    "mcp",
    "plugin",
    "plugins",
    "purge",
    "respawn",
    "rm",
    "setup-token",
    "stop",
    "kill",
    "ultrareview",
    "update",
    "upgrade",
];

/// `args` with the statusline merged into their `--settings` (or one put
/// first) when `wanted`; as they came otherwise. A settings file's path
/// is passed as it came (`with_statusline`): read into the arguments, the
/// file's values would show in the process list, and a large one could
/// pass the system's limit on one argument.
pub fn settings_args(mut args: Vec<String>, wanted: bool) -> Vec<String> {
    let subcommand = args
        .first()
        .is_some_and(|a| CLAUDE_SUBCOMMANDS.contains(&a.as_str()));
    if !wanted || subcommand {
        return args;
    }
    let given = |text: String| with_statusline(Some(text));
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let at = args[..end]
        .iter()
        .position(|a| a == "--settings" || a.starts_with("--settings="));
    match at {
        Some(i) if args[i] == "--settings" => {
            if i + 1 < end {
                let text = std::mem::take(&mut args[i + 1]);
                args[i + 1] = given(text).unwrap_or_default();
            }
        }
        Some(i) => {
            let text = args[i]["--settings=".len()..].to_string();
            let merged = given(text).unwrap_or_default();
            args[i] = format!("--settings={merged}");
        }
        None => {
            if let Some(settings) = with_statusline(None) {
                args.splice(0..0, ["--settings".to_string(), settings]);
            }
        }
    }
    args
}

/// `command` with the statusline in its `--settings` when its program is
/// `claude` and `statusline` (`statusline_wanted`, asked only then):
/// a Claude a command opens a tab or a split on, or respawns a pane with,
/// as `new-tab`, `split` and `respawn-pane` do.
pub fn claude_command(mut command: Vec<String>, statusline: impl FnOnce() -> bool) -> Vec<String> {
    let is_claude = command
        .first()
        .and_then(|p| Path::new(p).file_name())
        .is_some_and(|n| n == "claude");
    if !is_claude {
        return command;
    }
    let rest = command.split_off(1);
    command.extend(settings_args(rest, statusline()));
    command
}

/// `claude --resume <id>` as typed into a restored or reopened pane's
/// shell, with Switchboard's statusline by `--settings` when `statusline`
/// (`statusline_wanted`, asked by the caller), since that shell may define
/// no `claude` function to add it.
pub fn typed_resume(id: &str, statusline: bool) -> String {
    match statusline.then(|| with_statusline(None)).flatten() {
        Some(settings) => format!(
            "claude --settings {} --resume {id}",
            crate::worktree::shell_quote(&settings)
        ),
        None => format!("claude --resume {id}"),
    }
}

/// Every file of the plugin, by its path within it, plugin.json last.
pub fn files() -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = crate::assets::skills()
        .into_iter()
        .map(|(path, bytes)| (format!("skills/{path}"), bytes))
        .collect();
    // The modules first, then the entry that imports them and the hooks.json
    // that drops the commands they replace, so a write that fails midway
    // never leaves an entry naming a module that isn't there.
    files.push((
        format!("hooks/{STATUSLINE_MODULE}"),
        statusline_module().into_bytes(),
    ));
    files.push((format!("hooks/{AGENT_MODULE}"), agent_module().into_bytes()));
    files.push((
        format!("hooks/{}", super::permissions::MODULE),
        super::permissions::module().into_bytes(),
    ));
    files.push((format!("hooks/{ENTRY_MODULE}"), entry_module().into_bytes()));
    files.push((
        "hooks/hooks.json".into(),
        format!("{}\n", util::json_pretty(&hooks())).into_bytes(),
    ));
    files.push((
        ".claude-plugin/plugin.json".into(),
        format!("{}\n", util::json_pretty(&manifest())).into_bytes(),
    ));
    files
}

/// The part: the plugin written to `~/.local/share/switchboard/claude/plugin`.
pub fn run(r: &mut Report) -> Result<()> {
    write_to(&dir(), r)
}

/// The plugin written as the server starts, saying nothing but what went
/// wrong.
pub fn write_quietly() -> Result<()> {
    let mut report = Report::new(false);
    report.silent = true;
    run(&mut report)
}

/// How often the server looks at the clone's assets (src/assets.rs).
pub const ASSETS_LOOK: std::time::Duration = std::time::Duration::from_secs(10);

/// The server's look at the clone the build came from: every
/// `ASSETS_LOOK`, off its task, a hash of the paths, sizes and modified
/// times of the clone's
/// skills, Claude settings and part of CLAUDE.md, and the plugin and the
/// parts brought up to date (`switchboard setup --refresh`, whose
/// mark hashes what they are made from) when it moved,
/// or when where the assets come from changed (Settings'
/// `assets_from_checkout` turned on or off), so a skill landed in the clone
/// reaches the Claude sessions started after it with no rebuild or restart.
/// A build with no clone only looks at the setting, reading nothing else.
pub async fn follow_clone() {
    let mut seen = tokio::task::spawn_blocking(look).await.ok();
    let mut every = tokio::time::interval(ASSETS_LOOK);
    every.tick().await;
    // After a refresh that failed, the looks to let pass before the next
    // try, so a part that keeps failing starts a process once a minute.
    let mut failed_looks_left = 0u32;
    loop {
        every.tick().await;
        let Ok(now) = tokio::task::spawn_blocking(look).await else {
            continue;
        };
        if seen.as_ref() == Some(&now) || failed_looks_left > 0 {
            failed_looks_left = failed_looks_left.saturating_sub(1);
            continue;
        }
        let from = now.0.clone();
        let checkout = from
            .as_deref()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_path_buf);
        // The plugin, by the writer a new build's first run uses: in a
        // process of its own, `switchboard setup --refresh`, which runs the
        // build that changed rather than the one this server started with.
        let refreshed = tokio::task::spawn_blocking(move || {
            // A server started from a worktree's build outlives the
            // worktree: then the `switchboard` on the PATH refreshes.
            let exe = crate::util::exe()
                .ok()
                .filter(|exe| exe.is_file())
                .or_else(|| crate::util::which("switchboard"))
                .ok_or_else(|| std::io::Error::other("no switchboard to run"))?;
            // The clone this server chose, which a binary from the PATH
            // would choose for itself; none when it reads what it carries.
            let checkout = checkout.map(std::path::PathBuf::into_os_string);
            std::process::Command::new(exe)
                .args(["setup", "--refresh"])
                .env("SWITCHBOARD_CHECKOUT", checkout.unwrap_or_default())
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .status()
        })
        .await;
        // Remembered only once it worked, so a refresh that failed is tried
        // again at the next look.
        if !matches!(refreshed, Ok(Ok(status)) if status.success()) {
            failed_looks_left = 5;
        } else {
            seen = Some(now);
            match from {
                Some(dir) => eprintln!(
                    "switchboard server: Switchboard's parts brought up to date from {}",
                    home_tilde(&dir)
                ),
                None => eprintln!(
                    "switchboard server: Switchboard's parts brought back to what the binary carries"
                ),
            }
        }
    }
}

/// Where the assets come from now, and what is there.
fn look() -> (Option<std::path::PathBuf>, Option<u64>) {
    let dir = crate::assets::dir();
    let seen = dir.as_deref().map(crate::assets::fingerprint);
    (dir, seen)
}

/// The plugin written into `dir`: each file that differs, the ones a newer
/// build no longer ships removed, every one tried and the ones that
/// couldn't be said together at the end.
pub fn write_to(dir: &Path, r: &mut Report) -> Result<()> {
    let shown = home_tilde(dir);
    let list_file = dir.join(LIST);
    let before: Option<Vec<String>> = fs::read_to_string(&list_file).ok().map(|text| {
        text.lines()
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    });
    let files = files();
    let mut failed = Vec::new();
    let mut written = 0;
    // The hooks' files are in the order each relies on the ones before
    // (`files`), so once one fails the rest of them stay as they were.
    let mut hooks_failed = false;
    for (rel, bytes) in &files {
        let file = dir.join(rel);
        if hooks_failed && rel.starts_with("hooks/") {
            failed.push(format!(
                "{rel} (left as it was, an earlier hook file failing)"
            ));
            continue;
        }
        if fs::read(&file).is_ok_and(|now| now == *bytes) {
            continue;
        }
        if !r.check
            && let Err(e) = util::write_atomic(&file, bytes)
        {
            failed.push(format!("{rel} ({e})"));
            hooks_failed |= rel.starts_with("hooks/");
            continue;
        }
        written += 1;
    }
    let mut gone = 0;
    for rel in before.iter().flatten() {
        if files.iter().any(|(f, _)| f == rel) || rel.split('/').any(|p| p == ".." || p.is_empty())
        {
            continue;
        }
        let file = dir.join(rel);
        if !file.is_file() {
            continue;
        }
        if !r.check {
            match fs::remove_file(&file) {
                Ok(()) => {
                    // The folders it leaves empty go with it.
                    let mut parent = file.parent();
                    while let Some(p) = parent.filter(|p| *p != dir) {
                        if fs::remove_dir(p).is_err() {
                            break;
                        }
                        parent = p.parent();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    failed.push(format!("{rel} ({e})"));
                    continue;
                }
            }
        }
        gone += 1;
    }
    let list: String = files.iter().map(|(f, _)| format!("{f}\n")).collect();
    if !r.check
        && fs::read_to_string(&list_file).ok().as_deref() != Some(list.as_str())
        && let Err(e) = util::write_atomic(&list_file, &list)
    {
        failed.push(format!("{LIST} ({e})"));
    }
    let source = crate::assets::source_words();
    if before.is_none() {
        r.change(format!(
            "write Switchboard's plugin for Claude Code to {shown}, its skills and hooks {source}"
        ));
    } else if written + gone > 0 {
        let mut what = Vec::new();
        if written > 0 {
            what.push(format!(
                "{written} file{} written",
                if written == 1 { "" } else { "s" }
            ));
        }
        if gone > 0 {
            what.push(format!("{gone} no longer shipped removed"));
        }
        r.change(format!(
            "bring {shown} up to date ({}), its skills and hooks {source}",
            what.join(", ")
        ));
    }
    if failed.is_empty() {
        return Ok(());
    }
    bail!("could not write these in {shown}: {}", failed.join(", "))
}

/// `CLAUDE_CODE_PLUGIN_DIRS` for a pane: what the server was started with,
/// kept, and the plugin's directory after it, unless it is there already
/// (written out, or from `~`).
pub fn env_value(inherited: Option<&str>, plugin: &Path, home: &Path) -> String {
    let mut parts: Vec<String> = inherited
        .unwrap_or_default()
        .split(':')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    if !parts.iter().any(|p| names(p, plugin, home)) {
        parts.push(plugin.to_string_lossy().into_owned());
    }
    parts.join(":")
}

/// Whether an entry of the variable is the plugin's directory, written out
/// or from `~`.
fn names(entry: &str, plugin: &Path, home: &Path) -> bool {
    entry_path(entry, home).components().eq(plugin.components())
}

/// An entry of the variable as a path, `~` taken as the home.
fn entry_path(entry: &str, home: &Path) -> PathBuf {
    match entry.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(entry),
    }
}

/// `CLAUDE_CODE_PLUGIN_DIRS` for a Claude started now, from the value it
/// has: the plugin's directory added while panes load it (`on`,
/// `blocked::panes_load_plugin`), taken out while they don't, any other folder kept; `None` to leave
/// it unset. A new pane's (src/mux/server.rs) and `claude-plugin-dirs`'s.
pub fn value_now(current: Option<&str>, on: bool, plugin: &Path, home: &Path) -> Option<String> {
    if on {
        Some(env_value(current, plugin, home))
    } else {
        without_plugin(current, plugin, home)
    }
}

/// `CLAUDE_CODE_PLUGIN_DIRS` without the plugin's directory, the rest
/// kept; `None` when nothing is left.
pub fn without_plugin(inherited: Option<&str>, plugin: &Path, home: &Path) -> Option<String> {
    let kept: Vec<&str> = inherited
        .unwrap_or_default()
        .split(':')
        .filter(|p| !p.is_empty() && !names(p, plugin, home))
        .collect();
    (!kept.is_empty()).then(|| kept.join(":"))
}

/// A command whose environment can be changed: std's and tokio's.
pub trait Environment {
    fn set_var(&mut self, key: &str, value: &str);
    fn remove_var(&mut self, key: &str);
}

impl Environment for std::process::Command {
    fn set_var(&mut self, key: &str, value: &str) {
        self.env(key, value);
    }
    fn remove_var(&mut self, key: &str) {
        self.env_remove(key);
    }
}

impl Environment for tokio::process::Command {
    fn set_var(&mut self, key: &str, value: &str) {
        self.env(key, value);
    }
    fn remove_var(&mut self, key: &str) {
        self.env_remove(key);
    }
}

/// A `claude` Switchboard runs for itself (`claude -p`: the diff's story
/// and questions, the connectors, Notes' squash, today's todo note, the
/// relay's summaries, codex-review's reviewer) started without the plugin,
/// which a program in a pane would otherwise pass on from the pane's
/// environment: its hooks would speak for the tab, and its instructions and
/// skills are nothing such a run needs. Other plugin directories you set
/// are kept. Every place that starts one calls this.
pub fn headless(cmd: &mut impl Environment) {
    let inherited = std::env::var(ENV).ok();
    match without_plugin(inherited.as_deref(), &dir(), &paths::home()) {
        Some(value) => cmd.set_var(ENV, &value),
        None => cmd.remove_var(ENV),
    }
}

/// A skill's name without the plugin's in front: `switchboard:wt` and `wt`
/// are both `wt`.
pub fn bare(skill: &str) -> &str {
    skill
        .strip_prefix(NAME)
        .and_then(|rest| rest.strip_prefix(':'))
        .unwrap_or(skill)
}

/// Whether a prompt runs the skill `name`, typed bare or with the plugin's
/// name: `/today`, `/switchboard:today args`.
pub fn runs(prompt: &str, name: &str) -> bool {
    let Some(rest) = prompt.trim_start().strip_prefix('/') else {
        return false;
    };
    let rest = bare(rest);
    rest.strip_prefix(name)
        .is_some_and(|after| after.is_empty() || after.starts_with(char::is_whitespace))
}

/// Claude Code's version, from what `claude --version` printed
/// (`2.1.319 (Claude Code)`).
pub fn claude_version(said: &str) -> Option<(u64, u64, u64)> {
    let word = said.split_whitespace().next()?;
    let mut parts = word.split('.').map(|p| p.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    Some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sb-plugin-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn quiet(check: bool) -> Report {
        let mut r = Report::new(check);
        r.silent = true;
        r
    }

    #[test]
    fn the_variable_names_the_plugin_by_its_path_or_from_the_home() {
        let home = Path::new("/h");
        let plugin = Path::new("/h/.local/share/switchboard/claude/plugin");
        assert!(names_plugin(
            Some("/a:/h/.local/share/switchboard/claude/plugin"),
            plugin,
            home
        ));
        assert!(names_plugin(
            Some("~/.local/share/switchboard/claude/plugin"),
            plugin,
            home
        ));
        assert!(!names_plugin(Some("/a:/b"), plugin, home));
        assert!(!names_plugin(Some(""), plugin, home));
        assert!(!names_plugin(None, plugin, home));
    }

    #[test]
    fn a_tool_call_hook_of_the_asset_s_own_besides_switchboard_s_stays() {
        let mut events = json!({
            "PreToolUse": [
                {"hooks": [{"type": "command", "command": "switchboard hook PreToolUse"}]},
                {"matcher": "Bash", "hooks": [
                    {"type": "command", "command": "switchboard hook PreToolUse"},
                    {"type": "command", "command": "other"}
                ]}
            ],
            "PostToolUse": [{"hooks": [{"type": "command", "command": "switchboard hook PostToolUse"}]}],
            "Stop": [{"hooks": [{"type": "command", "command": "switchboard hook Stop"}]}]
        });
        drop_sent(events.as_object_mut().unwrap());
        assert_eq!(
            events,
            json!({
                "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "other"}]}],
                "Stop": [{"hooks": [{"type": "command", "command": "switchboard hook Stop"}]}]
            })
        );
    }

    #[test]
    fn the_hooks_module_sends_a_tool_call_only_where_the_asset_s_matchers_take_it() {
        assert!(AGENT_SOURCE.contains(AGENT_MATCHERS));
        let module = agent_module();
        assert!(
            !module.contains(AGENT_MATCHERS),
            "the matchers are filled in"
        );
        let asset = super::super::claude_settings::ours();
        for event in crate::agent::http::EVENTS {
            let matcher = asset["hooks"][event][0]["matcher"].as_str().unwrap();
            assert!(
                module.contains(&format!("\"{event}\":[{}]", json!(matcher))),
                "{event}'s matcher reaches the module"
            );
        }
    }

    #[test]
    fn its_hooks_are_the_asset_s_and_the_instructions_as_a_session_starts() {
        let asset = super::super::claude_settings::ours();
        let ours = hooks();
        let events = ours["hooks"].as_object().unwrap();
        // A tool call's hooks start no process: the module sends them.
        let sent = crate::agent::http::EVENTS;
        for event in sent {
            assert!(
                asset["hooks"].get(event).is_some(),
                "{event} is the asset's"
            );
            assert!(!events.contains_key(event), "{event} has no command");
        }
        assert!(entry_module().contains(&format!("from './{AGENT_MODULE}'")));
        for (event, groups) in asset["hooks"].as_object().unwrap() {
            if sent.contains(&event.as_str()) {
                continue;
            }
            let mine = events[event].as_array().unwrap();
            for group in groups.as_array().unwrap() {
                assert!(
                    mine.contains(group),
                    "{event}'s hooks as the asset has them"
                );
            }
        }
        assert_eq!(
            events.keys().collect::<Vec<_>>(),
            asset["hooks"]
                .as_object()
                .unwrap()
                .keys()
                .filter(|e| !sent.contains(&e.as_str()))
                .collect::<Vec<_>>(),
            "no event of its own"
        );
        let start = events["SessionStart"].as_array().unwrap();
        assert_eq!(
            start.len(),
            asset["hooks"]["SessionStart"].as_array().unwrap().len() + 1
        );
        assert_eq!(
            start.last().unwrap()["hooks"][0]["command"],
            CONTEXT_COMMAND
        );
        assert!(
            crate::cmd::COMMANDS
                .iter()
                .any(|c| format!("switchboard {}", c.name) == CONTEXT_COMMAND),
            "a command the binary has"
        );
        assert_eq!(manifest()["name"], NAME);
        let all = files();
        assert_eq!(all.last().unwrap().0, ".claude-plugin/plugin.json");
        assert!(all.iter().any(|(f, _)| f == "skills/wt/SKILL.md"));
    }

    #[test]
    fn it_is_written_once_put_right_and_what_is_no_longer_shipped_removed() {
        let dir = temp("write");
        let mut r = quiet(true);
        write_to(&dir, &mut r).unwrap();
        assert_eq!(r.changes, 1);
        assert!(!dir.exists(), "--check writes nothing");

        let mut r = quiet(false);
        write_to(&dir, &mut r).unwrap();
        assert_eq!(r.changes, 1);
        for (rel, bytes) in files() {
            assert_eq!(fs::read(dir.join(&rel)).unwrap(), bytes, "{rel}");
        }
        let mut r = quiet(false);
        write_to(&dir, &mut r).unwrap();
        assert_eq!(r.changes, 0, "nothing the second time");

        // A file changed, one a newer build no longer ships, and the
        // packages a skill installed for itself.
        fs::write(dir.join("skills/wt/SKILL.md"), "edited\n").unwrap();
        fs::write(dir.join("skills/wt/old.md"), "old\n").unwrap();
        fs::create_dir_all(dir.join("skills/gone")).unwrap();
        fs::write(dir.join("skills/gone/SKILL.md"), "gone\n").unwrap();
        let mut list = fs::read_to_string(dir.join(LIST)).unwrap();
        list.push_str("skills/wt/old.md\nskills/gone/SKILL.md\n");
        fs::write(dir.join(LIST), list).unwrap();
        let modules = dir.join("skills/walkthrough/scripts/node_modules/x");
        fs::create_dir_all(&modules).unwrap();
        fs::write(modules.join("index.js"), "").unwrap();
        let mut r = quiet(false);
        write_to(&dir, &mut r).unwrap();
        assert_eq!(r.changes, 1);
        assert_ne!(
            fs::read_to_string(dir.join("skills/wt/SKILL.md")).unwrap(),
            "edited\n"
        );
        assert!(!dir.join("skills/wt/old.md").exists());
        assert!(!dir.join("skills/gone").exists(), "its folder went with it");
        assert!(modules.join("index.js").exists(), "the packages are kept");
        let mut r = quiet(false);
        write_to(&dir, &mut r).unwrap();
        assert_eq!(r.changes, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pane_s_variable_keeps_what_was_there_and_names_the_plugin_once() {
        let home = Path::new("/home/me");
        let plugin = home.join(paths::PLUGIN);
        let p = plugin.to_string_lossy().into_owned();
        assert_eq!(env_value(None, &plugin, home), p);
        assert_eq!(env_value(Some(""), &plugin, home), p);
        assert_eq!(
            env_value(Some("/opt/mine"), &plugin, home),
            format!("/opt/mine:{p}")
        );
        assert_eq!(
            env_value(Some(&format!("/opt/mine:{p}")), &plugin, home),
            format!("/opt/mine:{p}"),
            "not added twice"
        );
        assert_eq!(
            env_value(
                Some("~/.local/share/switchboard/claude/plugin/:/opt/b"),
                &plugin,
                home
            ),
            "~/.local/share/switchboard/claude/plugin/:/opt/b",
            "nor when named from ~"
        );
        assert_eq!(
            env_value(Some("::/opt/a::"), &plugin, home),
            format!("/opt/a:{p}")
        );
    }

    #[test]
    fn a_claude_started_now_takes_the_plugin_unless_the_policy_forbids_it() {
        let home = Path::new("/home/u");
        let plugin = home.join(".local/share/switchboard/claude/plugin");
        let p = plugin.to_string_lossy().into_owned();
        let stale = format!("/opt/mine:{p}");
        assert_eq!(
            value_now(Some(&stale), true, &plugin, home),
            Some(stale.clone())
        );
        assert_eq!(
            value_now(Some("/opt/mine"), true, &plugin, home),
            Some(stale.clone()),
            "on: added where a shell from before had it out"
        );
        assert_eq!(
            value_now(Some(&stale), false, &plugin, home),
            Some("/opt/mine".to_string()),
            "off: taken out, the rest kept"
        );
        assert_eq!(value_now(Some(&p), false, &plugin, home), None);
        assert_eq!(value_now(None, false, &plugin, home), None);
    }

    #[test]
    fn a_headless_claude_gets_every_plugin_directory_but_switchboard_s() {
        let home = Path::new("/home/me");
        let plugin = home.join(paths::PLUGIN);
        let p = plugin.to_string_lossy().into_owned();
        assert_eq!(without_plugin(None, &plugin, home), None);
        assert_eq!(without_plugin(Some(&p), &plugin, home), None);
        assert_eq!(
            without_plugin(
                Some(&format!(
                    "/opt/a:{p}:~/.local/share/switchboard/claude/plugin/:/opt/b"
                )),
                &plugin,
                home
            )
            .as_deref(),
            Some("/opt/a:/opt/b")
        );
        assert_eq!(
            without_plugin(Some("/opt/a"), &plugin, home).as_deref(),
            Some("/opt/a")
        );
        let mut cmd = std::process::Command::new("true");
        headless(&mut cmd);
    }

    #[test]
    fn a_skill_is_known_by_its_bare_name_or_the_plugin_s() {
        assert_eq!(bare("switchboard:wt"), "wt");
        assert_eq!(bare("wt"), "wt");
        assert_eq!(bare("switchboarding"), "switchboarding");
        assert!(runs("/today", "today"));
        assert!(runs("  /switchboard:today now", "today"));
        assert!(!runs("/todays", "today"));
        assert!(!runs("/other:today", "today"));
        assert!(!runs("today", "today"));
    }

    #[test]
    fn claude_code_s_version_is_read_from_what_it_says() {
        assert_eq!(claude_version("2.1.319 (Claude Code)\n"), Some((2, 1, 319)));
        assert!(claude_version("2.1.279 (Claude Code)").unwrap() < CLAUDE_VERSION);
        assert_eq!(claude_version(""), None);
        assert_eq!(claude_version("Claude Code"), None);
    }

    #[test]
    fn a_start_s_own_settings_flag_takes_the_statusline_and_none_gets_one() {
        let v = |s: &[&str]| s.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let ours = with_statusline(None).unwrap();
        assert_eq!(
            settings_args(v(&["--resume", "x"]), true),
            v(&["--settings", &ours, "--resume", "x"])
        );
        assert_eq!(
            settings_args(v(&["--resume", "x"]), false),
            v(&["--resume", "x"])
        );
        let merged = with_statusline(Some(r#"{"model":"haiku"}"#.into())).unwrap();
        assert_eq!(
            settings_args(v(&["--settings", r#"{"model":"haiku"}"#]), true),
            v(&["--settings", &merged])
        );
        assert_eq!(
            settings_args(v(&[r#"--settings={"model":"haiku"}"#]), true),
            v(&[&format!("--settings={merged}")])
        );
        // After `--`, an argument of the prompt's.
        assert_eq!(
            settings_args(v(&["--", "--settings"]), true),
            v(&["--settings", &ours, "--", "--settings"])
        );
        // A file's path, as it came.
        assert_eq!(
            settings_args(v(&["--settings", "s.json"]), true),
            v(&["--settings", "s.json"])
        );
        assert_eq!(
            claude_command(v(&["/bin/claude", "-c"]), || true),
            v(&["/bin/claude", "--settings", &ours, "-c"])
        );
        assert_eq!(claude_command(v(&["vim", "x"]), || true), v(&["vim", "x"]));
        // A subcommand, which starts no session, as it came.
        assert_eq!(
            claude_command(v(&["claude", "mcp", "list"]), || true),
            v(&["claude", "mcp", "list"])
        );
        assert_eq!(typed_resume("ab-1", false), "claude --resume ab-1");
        assert!(typed_resume("ab-1", true).starts_with("claude --settings '{"));
        assert!(typed_resume("ab-1", true).ends_with("}' --resume ab-1"));
    }

    #[test]
    fn the_flag_s_settings_carry_the_statusline_merged_into_a_start_s_own() {
        let statusline = json!({ "type": "command", "command": "switchboard statusline" });
        let parsed = |s: Option<String>| serde_json::from_str::<Value>(&s.unwrap()).unwrap();
        assert_eq!(
            parsed(with_statusline(None)),
            json!({ "statusLine": statusline })
        );
        assert_eq!(
            parsed(with_statusline(Some(
                r#"{"permissions":{"allow":["Bash(x)"]}}"#.into()
            ))),
            json!({ "permissions": { "allow": ["Bash(x)"] }, "statusLine": statusline })
        );
        // A file's path is left as it came.
        assert_eq!(
            with_statusline(Some("/tmp/s.json".into())).as_deref(),
            Some("/tmp/s.json")
        );
    }

    /// Runs the statusline module's `settings.read` hook with node over
    /// `merged`, the settings the hooks beneath it answered, and gives what
    /// it answers and whether it asked `switchboard setting`; `None` with no
    /// node.
    fn run_statusline_hook(merged: Value) -> Option<(Value, bool)> {
        let dir = temp("statusline-hook");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("statusline.mjs"), statusline_module()).unwrap();
        let driver = format!(
            "import {{ register }} from './statusline.mjs';
let hook; register((_, h) => {{ hook = h; }});
let asked = false;
const $ = {{ process: {{ run: async () => {{ asked = true; return {{ exitCode: 0, stdout: 'on\\n' }}; }} }} }};
const read = await hook($, {{}}, async () => ({{ value: {merged} }}));
console.log(JSON.stringify({{ read, asked }}));"
        );
        fs::write(dir.join("driver.mjs"), driver).unwrap();
        let out = match std::process::Command::new("node")
            .arg(dir.join("driver.mjs"))
            .output()
        {
            Ok(out) => out,
            Err(_) => {
                eprintln!("skipped: no node");
                return None;
            }
        };
        let _ = fs::remove_dir_all(&dir);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
        Some((
            answer["read"]["value"].clone(),
            answer["asked"] == json!(true),
        ))
    }

    #[test]
    fn the_statusline_hook_leaves_settings_that_already_hold_it_alone() {
        let ours = super::super::claude_settings::ours()["statusLine"].clone();
        // From the flag: left as it came, and nothing asked.
        let flagged = json!({ "model": "haiku", "statusLine": ours });
        let Some((read, asked)) = run_statusline_hook(flagged.clone()) else {
            return;
        };
        assert_eq!(read, flagged);
        assert!(!asked);
        // A statusline of yours: Switchboard's over it, as before.
        let yours = json!({ "statusLine": { "type": "command", "command": "mine" } });
        let (read, asked) = run_statusline_hook(yours).unwrap();
        assert_eq!(read, json!({ "statusLine": ours }));
        assert!(asked);
    }
}
