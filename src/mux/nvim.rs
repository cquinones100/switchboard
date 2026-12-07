//! Neovim's `C-w` h, j, k and l past its edge windows: a Lua plugin
//! (`assets/nvim/switchboard.lua`) that moves to the Switchboard pane beside
//! it with `select-pane`, put on the runtimepath of Neovim started in a pane
//! through `XDG_DATA_DIRS`, never through your own Neovim config.
//!
//! Each server writes it, as it starts, into its own state directory
//! (`nvim-data/nvim/site/plugin/switchboard.lua`), with the binary it was
//! started from in `nvim-data/bin`, which the plugin reads at each press.

use std::path::{Path, PathBuf};

use crate::settings;

/// The plugin, compiled in: never a checkout's copy, which would run a
/// repository's Lua without a trust check.
const PLUGIN: &str = include_str!("../../assets/nvim/switchboard.lua");

/// The name of the directory each server adds to `XDG_DATA_DIRS`.
const DIR: &str = "nvim-data";

/// The plugin's place in that directory, by which an entry a server added,
/// this one's or an outer workspace's, is known from another `nvim-data`.
const PLUGIN_FILE: &str = "nvim/site/plugin/switchboard.lua";

/// `XDG_DATA_DIRS`' default where it isn't set, as the XDG spec gives it.
const DEFAULT_DATA_DIRS: &str = "/usr/local/share:/usr/share";

/// This server's entry: `nvim-data` in its state directory.
pub fn data_dir() -> PathBuf {
    crate::paths::state_dir().join(DIR)
}

/// Writes the plugin and the binary the server was started from into
/// `nvim-data`, before a pane opens.
pub fn write(binary: Option<&Path>) {
    let dir = data_dir();
    let plugin = dir.join(PLUGIN_FILE);
    let bin = binary
        .map(|b| format!("{}\n", b.display()))
        .unwrap_or_default();
    for (file, contents) in [(plugin, PLUGIN.to_string()), (dir.join("bin"), bin)] {
        if let Err(e) = crate::util::write_atomic(&file, contents) {
            eprintln!("switchboard server: {}: {e}", file.display());
        }
    }
}

/// `XDG_DATA_DIRS` for a new pane, else `None` to leave it as inherited.
pub fn pane_env() -> Option<(String, String)> {
    let on = settings::is_on(settings::Key::NVIM_PANE_EDGES)
        && settings::is_on(settings::Key::CTRL_W_PANES);
    let inherited = std::env::var("XDG_DATA_DIRS").ok();
    data_dirs(inherited.as_deref(), on.then(data_dir).as_deref())
        .map(|value| ("XDG_DATA_DIRS".to_string(), value))
}

/// `inherited` without any server's `nvim-data` entry, with `ours` first
/// when given; `None` when that leaves it as it was.
fn data_dirs(inherited: Option<&str>, ours: Option<&Path>) -> Option<String> {
    let is_ours = |entry: &&str| {
        let entry = Path::new(entry);
        entry.file_name().is_some_and(|n| n == DIR) && entry.join(PLUGIN_FILE).is_file()
    };
    let kept: Vec<&str> = inherited
        .unwrap_or_default()
        .split(':')
        .filter(|e| !e.is_empty() && !is_ours(e))
        .collect();
    let had_ours = inherited.is_some_and(|i| i.split(':').any(|e| is_ours(&e)));
    if ours.is_none() && !had_ours {
        return None;
    }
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
        let top = std::env::temp_dir().join(format!("sb-nvim-{}", std::process::id()));
        let outer = top.join("outer/nvim-data");
        std::fs::create_dir_all(outer.join("nvim/site/plugin")).unwrap();
        std::fs::write(outer.join(PLUGIN_FILE), "").unwrap();
        // Another program's nvim-data, with no plugin of a server's, stays.
        let other = top.join("other/nvim-data");
        std::fs::create_dir_all(&other).unwrap();
        let (outer, other) = (outer.display(), other.display());
        let ours = Path::new("/s/inner/nvim-data");
        assert_eq!(
            data_dirs(None, Some(ours)).as_deref(),
            Some("/s/inner/nvim-data:/usr/local/share:/usr/share")
        );
        assert_eq!(
            data_dirs(Some(&format!("{outer}:/opt/share")), Some(ours)),
            Some("/s/inner/nvim-data:/opt/share".to_string())
        );
        assert_eq!(
            data_dirs(Some(&format!("{outer}:{other}")), None),
            Some(other.to_string())
        );
        assert_eq!(
            data_dirs(Some(&outer.to_string()), None).as_deref(),
            Some(DEFAULT_DATA_DIRS)
        );
        assert_eq!(data_dirs(Some(&other.to_string()), None), None);
        assert_eq!(data_dirs(None, None), None);
        std::fs::remove_dir_all(top).unwrap();
    }
}
