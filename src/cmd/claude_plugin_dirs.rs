//! `switchboard claude-plugin-dirs`: what `CLAUDE_CODE_PLUGIN_DIRS` holds for
//! a Claude started now in one of Switchboard's panes, from the variable as
//! the shell has it (`setup::plugin::value_now`, the rule a new pane gets it
//! by): Switchboard's plugin added unless Claude Code's managed settings
//! forbid it (src/setup/blocked.rs) or an earlier version's hooks are still
//! in `~/.claude/settings.json` (an older build's server still running, which
//! takes them out as the new one starts), where the plugin would run each
//! twice; any other folder kept, and an empty line for none. The `claude`
//! function `wt`'s `init` prints runs it at each launch, since a shell open
//! from before keeps the value it started with.
//!
//! With `--with-settings` the line is the second, after the settings that
//! Claude is given with `--settings` (`plugin::pane_settings`,
//! Switchboard's statusline), an empty line for none, so the function asks
//! both of one process; `--given <settings>` is the `--settings` the
//! start passes itself, the line then that with the statusline merged in,
//! empty when nothing changes (a file's path). With `--as-is` the
//! settings are given only while the variable as the shell has it names
//! the plugin, for a start that keeps the shell's directories (`wtb`'s and
//! `wtpr`'s), so a shell whose rc took the plugin out gets none of it.

use std::process::ExitCode;

use crate::paths;
use crate::setup::{blocked, claude_settings, plugin};

pub fn main(args: Vec<String>) -> ExitCode {
    let (with_settings, as_is) = match args.as_slice() {
        [] => (None, false),
        [flag] if flag == "--with-settings" => (Some(None), false),
        [flag, as_is] if flag == "--with-settings" && as_is == "--as-is" => (Some(None), true),
        [flag, given, value] if flag == "--with-settings" && given == "--given" => {
            (Some(Some(value.clone())), false)
        }
        _ => {
            eprintln!(
                "Usage: switchboard claude-plugin-dirs [--with-settings [--as-is | --given <settings>]]"
            );
            return ExitCode::from(2);
        }
    };
    let current = std::env::var(plugin::ENV).ok();
    let kept =
        !as_is || plugin::names_plugin(current.as_deref(), &paths::plugin_dir(), &paths::home());
    let loads = blocked::panes_load_plugin() && !claude_settings::has_hooks() && kept;
    let now = plugin::value_now(
        current.as_deref(),
        loads,
        &paths::plugin_dir(),
        &paths::home(),
    );
    if let Some(given) = with_settings {
        // None where the plugin is withheld, as Claude then draws yours.
        let settings =
            plugin::pane_settings(given.clone()).filter(|s| loads && Some(s) != given.as_ref());
        println!("{}", settings.unwrap_or_default());
    }
    println!("{}", now.unwrap_or_default());
    ExitCode::SUCCESS
}
