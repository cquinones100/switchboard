//! Neovim's `C-w` h, j, k and l past its edge windows (src/mux/nvim.rs):
//! the plugin each server writes into its own state directory, the
//! `XDG_DATA_DIRS` entry its panes get, and Neovim moving the workspace's
//! focus from its edge.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::common::{self, TestServer};

/// `XDG_DATA_DIRS`' default, which the test's servers start with, so a
/// pane's holds only its own entry and it.
const DEFAULT: &str = "/usr/local/share:/usr/share";

/// The pane's id that has the focus in the current tab.
fn active_pane(server: &TestServer) -> String {
    let list = server.list();
    let tabs = list["sessions"][0]["tabs"].as_array().unwrap();
    let tab = tabs.iter().find(|t| t["current"] == true).unwrap();
    tab["panes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["active"] == true)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Waits until `pred` holds of the pane's screen, giving it.
fn wait_screen(server: &TestServer, pane: &str, what: &str, pred: impl Fn(&str) -> bool) -> String {
    let deadline = common::deadline(Duration::from_secs(10));
    loop {
        let screen = server.ok(&["capture-pane", "-t", pane]);
        if pred(&screen) {
            return screen;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what}: {screen}\n{}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What `$XDG_DATA_DIRS` is in the first pane, as its shell echoes it.
fn data_dirs_in_a_pane(server: &TestServer) -> String {
    let mut client = server.attach(120, 24);
    client.wait_text("$");
    let pane = active_pane(server);
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        "echo \"dirs=[${XDG_DATA_DIRS-unset}]\"; echo dirs-done",
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    let found = |text: &str| {
        text.lines()
            .find(|l| l.starts_with("dirs=["))
            .map(|l| l.trim_end().to_string())
    };
    // A line of its own after the value, so the value is whole once it shows.
    let screen = wait_screen(server, &pane, "the echo", |s| {
        s.lines().any(|l| l.trim_end() == "dirs-done")
    });
    found(&screen).unwrap()
}

fn entry(server: &TestServer) -> PathBuf {
    server.state.join("nvim-data")
}

#[test]
fn a_pane_gets_its_server_s_entry_while_the_setting_is_on_and_no_other_server_s() {
    // An outer workspace's entry, as its pane names it.
    let outer_entry = "/tmp/outer-state/nvim-data";
    let outer = format!("{outer_entry}:{DEFAULT}");
    for inherited in [DEFAULT, outer.as_str()] {
        let env = [
            ("XDG_DATA_DIRS", inherited),
            ("SWITCHBOARD_NVIM_DATA", outer_entry),
        ];
        // A pane's entries: what its login shell may add after the
        // server's (a Linux profile script appends its own) is left out by
        // comparing the start, entry by entry, and the only nvim-data entry
        // anywhere is the server's own, once.
        let check = |server: &TestServer, want: Vec<String>| {
            let dirs = data_dirs_in_a_pane(server);
            let got: Vec<&str> = dirs
                .strip_prefix("dirs=[")
                .and_then(|d| d.strip_suffix(']'))
                .unwrap_or_else(|| panic!("{dirs}"))
                .split(':')
                .collect();
            assert!(
                got.len() >= want.len() && got[..want.len()] == want[..],
                "{dirs} starts with {want:?}"
            );
            let nvim = |e: &&str| Path::new(e).file_name().is_some_and(|n| n == "nvim-data");
            let got_nvim: Vec<&str> = got.iter().copied().filter(nvim).collect();
            let want_nvim: Vec<&str> = want.iter().map(String::as_str).filter(nvim).collect();
            assert_eq!(got_nvim, want_nvim, "{dirs}");
        };
        let defaults = || DEFAULT.split(':').map(String::from);
        let on = TestServer::start_with_env(&env);
        let mut want = vec![entry(&on).display().to_string()];
        want.extend(defaults());
        check(&on, want);
        let off = TestServer::start_with_env_and_settings(&env, r#"{"nvim_pane_edges": false}"#);
        check(&off, defaults().collect());
    }
}

#[test]
fn each_server_writes_its_own_plugin_naming_its_own_binary() {
    let first = TestServer::start();
    let (second, copy) = TestServer::start_from_copy();
    // A command answered once the server has written them, after its socket.
    first.list();
    second.list();
    for (server, bin) in [(&first, PathBuf::from(common::BIN)), (&second, copy)] {
        let dir = entry(server);
        let plugin = std::fs::read_to_string(dir.join("nvim/site/plugin/switchboard.lua")).unwrap();
        assert!(plugin.contains("select-pane"), "{plugin}");
        assert_eq!(
            std::fs::read_to_string(dir.join("bin")).unwrap(),
            format!("{}\n", bin.display())
        );
        // The loader in Neovim's own data directory, in the test's home.
        let loader = server
            .home
            .join(".local/share/nvim/site/plugin/switchboard.lua");
        let loader = std::fs::read_to_string(loader).unwrap();
        assert!(loader.contains("SWITCHBOARD_NVIM_DATA"), "{loader}");
    }
}

/// Neovim 0.7 or later on the PATH, which the plugin needs, else `None`,
/// where the test is skipped (CI's Linux job installs it).
fn nvim() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let nvim = std::env::split_paths(&path)
        .map(|d| d.join("nvim"))
        .find(|p| p.is_file())?;
    let out = std::process::Command::new(&nvim)
        .arg("--version")
        .output()
        .ok()?;
    let version = String::from_utf8_lossy(&out.stdout);
    let mut numbers = version.lines().next()?.strip_prefix("NVIM v")?.split('.');
    let major: u32 = numbers.next()?.parse().ok()?;
    let minor: u32 = numbers.next()?.parse().ok()?;
    (major > 0 || minor >= 7).then_some(nvim)
}

/// Starts Neovim in `pane` under the test's home alone: none of your
/// config, data or the real server reached. Its data is the home's
/// `~/.local/share`, where the server wrote the loader, and its init resets
/// the runtimepath as lazy.nvim's default does, dropping the pane's
/// `XDG_DATA_DIRS` entry, so the loader is what brings the plugin in.
fn start_nvim(server: &TestServer, pane: &str, nvim: &Path) {
    let xdg = server.home.join("xdg");
    for d in ["config/nvim", "state", "cache", "empty"] {
        std::fs::create_dir_all(xdg.join(d)).unwrap();
    }
    std::fs::write(
        xdg.join("config/nvim/init.lua"),
        "vim.opt.rtp = { vim.fn.stdpath('config'), vim.fn.stdpath('data') .. '/site', vim.env.VIMRUNTIME }\n",
    )
    .unwrap();
    let data = server.home.join(".local/share").display().to_string();
    let x = |d: &str| {
        if d == "data" {
            return data.clone();
        }
        xdg.join(d).display().to_string()
    };
    let line = format!(
        "exec env -u VIMINIT -u EXINIT -u MYVIMRC -u NVIM_APPNAME -u VIMRUNTIME -u VIM XDG_CONFIG_HOME={} XDG_DATA_HOME={} XDG_STATE_HOME={} XDG_CACHE_HOME={} XDG_CONFIG_DIRS={} {} -n",
        x("config"),
        x("data"),
        x("state"),
        x("cache"),
        x("empty"),
        nvim.display()
    );
    server.ok(&["send-keys", "-t", pane, "-l", &line]);
    server.ok(&["send-keys", "-t", pane, "Enter"]);
    wait_screen(server, pane, "Neovim started", |s| {
        s.lines().filter(|l| l.starts_with('~')).count() > 3
    });
}

/// Neovim's current window, from `:echo winnr()` on its screen: the line the
/// echo prints whole, to its closing `;`, never the command line typed,
/// which holds `win=` too. Typed
/// on the client's connection alone, behind the keys it checks, which a key
/// sent on a connection of its own could overtake.
fn winnr(server: &TestServer, pane: &str, client: &mut common::TestClient) -> String {
    client.type_text(":echo 'win=' . winnr() . ';'\r");
    let echoed = |s: &str| {
        s.lines()
            .filter_map(|l| l.trim_end().strip_prefix("win=")?.strip_suffix(';'))
            .find(|n| !n.is_empty())
            .map(str::to_string)
    };
    let screen = wait_screen(server, pane, "the echo", |s| echoed(s).is_some());
    let got = echoed(&screen).unwrap_or_default();
    client.type_text(":echo ''\r");
    wait_screen(server, pane, "the echo cleared", |s| !s.contains("win="));
    got
}

#[test]
fn neovim_s_c_w_h_at_its_edge_moves_to_the_pane_on_the_left() {
    let Some(nvim) = nvim() else {
        eprintln!("nvim isn't on the PATH: skipped");
        return;
    };
    let server = TestServer::start_with_env(&[("XDG_DATA_DIRS", DEFAULT)]);
    let mut client = server.attach(160, 40);
    client.wait_text("$");
    let left = active_pane(&server);
    server.ok(&["split", "-R"]);
    let right = active_pane(&server);
    assert_ne!(left, right);
    wait_screen(&server, &right, "the right pane's prompt", |s| {
        s.contains('$')
    });
    start_nvim(&server, &right, &nvim);

    let focus_becomes = |want: &str| {
        let deadline = common::deadline(Duration::from_secs(10));
        while active_pane(&server) != want {
            assert!(
                std::time::Instant::now() < deadline,
                "focus on {want}: {}",
                server.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let c_w = |client: &mut common::TestClient, key: &[u8]| {
        client.send(b"\x17");
        client.send(key);
    };

    // From Neovim's only window, out to the left pane.
    c_w(&mut client, b"h");
    focus_becomes(&left);

    // Back in the right pane, split: the first C-w h stays in Neovim.
    server.ok(&["select-pane", "-t", &right]);
    focus_becomes(&right);
    client.type_text(":vsplit\r");
    c_w(&mut client, b"l");
    assert_eq!(winnr(&server, &right, &mut client), "2");
    c_w(&mut client, b"h");
    assert_eq!(winnr(&server, &right, &mut client), "1");
    assert_eq!(active_pane(&server), right);
    // The second leaves it.
    c_w(&mut client, b"h");
    focus_becomes(&left);
}
