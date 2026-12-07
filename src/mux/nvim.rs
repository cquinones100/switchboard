//! Neovim's `C-w` h, j, k and l past its edge windows: a Lua plugin
//! (`assets/nvim/switchboard.lua`) that moves to the Switchboard pane beside
//! it with `select-pane`, put on the runtimepath of Neovim started in a pane
//! through `XDG_DATA_DIRS`, never through your own Neovim config.
//!
//! Each server writes it, as it starts, into its own state directory
//! (`nvim-data/nvim/site/plugin/switchboard.lua`), with the binary it was
//! started from in `nvim-data/bin`, which the plugin reads at each press.
//! A plugin manager that resets the runtimepath (lazy.nvim's default) drops
//! that entry, so each server also writes a loader into Neovim's own data
//! directory (`~/.local/share/nvim/site/plugin/switchboard.lua`), which it
//! keeps: the loader sources the plugin `$SWITCHBOARD_NVIM_DATA` names, and
//! does nothing where that is empty.

use std::path::{Path, PathBuf};

use crate::settings;

/// The plugin, compiled in: never a checkout's copy, which would run a
/// repository's Lua without a trust check.
const PLUGIN: &str = include_str!("../../assets/nvim/switchboard.lua");

/// The loader, the same for every server and build.
const LOADER: &str = include_str!("../../assets/nvim/loader.lua");

/// The name of the directory each server adds to `XDG_DATA_DIRS`.
const DIR: &str = "nvim-data";

/// The plugin's place in that directory.
const PLUGIN_FILE: &str = "nvim/site/plugin/switchboard.lua";

/// The variable naming the entry a server added to a pane's
/// `XDG_DATA_DIRS`, so a server started inside another's pane takes out
/// that entry alone, never another program's directory.
const ADDED: &str = "SWITCHBOARD_NVIM_DATA";

/// `XDG_DATA_DIRS`' default where it isn't set, as the XDG spec gives it.
const DEFAULT_DATA_DIRS: &str = "/usr/local/share:/usr/share";

/// This server's entry: `nvim-data` in its state directory, absolute, since
/// a pane's Neovim starts in a directory of its own.
pub fn data_dir() -> PathBuf {
    let dir = crate::paths::state_dir().join(DIR);
    std::path::absolute(&dir).unwrap_or(dir)
}

/// Writes the plugin and the binary the server was started from into
/// `nvim-data`, once the server holds its socket and before a pane opens.
pub fn write(binary: Option<&Path>) {
    let dir = data_dir();
    let plugin = dir.join(PLUGIN_FILE);
    let bin = binary
        .map(|b| format!("{}\n", b.display()))
        .unwrap_or_default();
    let loader = neovim_data().join(PLUGIN_FILE);
    let mut files = vec![(plugin, PLUGIN.to_string()), (dir.join("bin"), bin)];
    if loader_is_ours_or_missing(&loader) {
        files.push((loader, LOADER.to_string()));
    } else {
        eprintln!(
            "switchboard server: {} isn't Switchboard's, so it is left as it is",
            loader.display()
        );
    }
    for (file, contents) in files {
        if let Err(e) = crate::util::write_atomic(&file, contents) {
            eprintln!("switchboard server: {}: {e}", file.display());
        }
    }
}

/// Whether the loader's place holds no file, or one a server wrote, which
/// it may write again; a file of the same name that is yours stays.
fn loader_is_ours_or_missing(file: &Path) -> bool {
    match std::fs::read_to_string(file) {
        Ok(text) => text.starts_with(LOADER.lines().next().unwrap_or_default()),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Neovim's own data directory without an app name of its own:
/// `$XDG_DATA_HOME`, else `~/.local/share`, as `stdpath('data')`'s parent.
fn neovim_data() -> PathBuf {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) if Path::new(&d).is_absolute() => PathBuf::from(d),
        _ => crate::paths::home().join(".local/share"),
    }
}

/// A new pane's `XDG_DATA_DIRS`, unless it stays as inherited, and the
/// entry this server added to it, empty for none.
pub fn pane_env() -> Vec<(String, String)> {
    let on = settings::is_on(settings::Key::NVIM_PANE_EDGES)
        && settings::is_on(settings::Key::CTRL_W_PANES);
    let ours = on.then(data_dir);
    let inherited = std::env::var("XDG_DATA_DIRS").ok();
    let added = std::env::var(ADDED).ok();
    let mut env = vec![(
        ADDED.to_string(),
        ours.as_ref()
            .map(|d| d.display().to_string())
            .unwrap_or_default(),
    )];
    if let Some(value) = data_dirs(inherited.as_deref(), added.as_deref(), ours.as_deref()) {
        env.push(("XDG_DATA_DIRS".to_string(), value));
    }
    env
}

/// `inherited` without the entry an outer server `added`, with `ours`
/// first when given; `None` when that leaves it as it was.
fn data_dirs(inherited: Option<&str>, added: Option<&str>, ours: Option<&Path>) -> Option<String> {
    let added = added.filter(|a| !a.is_empty());
    let is_added = |entry: &str| Some(entry) == added;
    let had_added = inherited.is_some_and(|i| i.split(':').any(is_added));
    if ours.is_none() && !had_added {
        return None;
    }
    let kept: Vec<&str> = inherited
        .unwrap_or_default()
        .split(':')
        .filter(|e| !e.is_empty() && !is_added(e))
        .collect();
    let rest = if kept.is_empty() {
        DEFAULT_DATA_DIRS.to_string()
    } else {
        kept.join(":")
    };
    Some(match ours {
        Some(dir) => format!("{}:{rest}", dir.display()),
        None => rest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ours_goes_first_and_an_outer_server_s_is_taken_out() {
        let outer = Some("/s/outer/nvim-data");
        let ours = Path::new("/s/inner/nvim-data");
        assert_eq!(
            data_dirs(None, None, Some(ours)).as_deref(),
            Some("/s/inner/nvim-data:/usr/local/share:/usr/share")
        );
        assert_eq!(
            data_dirs(Some("/s/outer/nvim-data:/opt/share"), outer, Some(ours)).as_deref(),
            Some("/s/inner/nvim-data:/opt/share")
        );
        // Another program's nvim-data, which no server added, stays.
        assert_eq!(
            data_dirs(Some("/s/outer/nvim-data:/opt/nvim-data"), outer, None).as_deref(),
            Some("/opt/nvim-data")
        );
        assert_eq!(data_dirs(Some("/opt/nvim-data"), None, None), None);
        assert_eq!(data_dirs(Some("/opt/nvim-data"), Some(""), None), None);
        assert_eq!(
            data_dirs(Some("/s/outer/nvim-data"), outer, None).as_deref(),
            Some(DEFAULT_DATA_DIRS)
        );
        assert_eq!(data_dirs(None, None, None), None);
    }

    #[test]
    fn a_file_of_yours_where_the_loader_goes_stays() {
        let dir = std::env::temp_dir().join(format!("sb-nvim-loader-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("switchboard.lua");
        assert!(loader_is_ours_or_missing(&file));
        std::fs::write(&file, LOADER).unwrap();
        assert!(loader_is_ours_or_missing(&file));
        std::fs::write(&file, "-- my own plugin\n").unwrap();
        assert!(!loader_is_ours_or_missing(&file));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
