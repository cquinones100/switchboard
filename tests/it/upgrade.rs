//! Restarting the server on a new build in place (`switchboard upgrade`): a
//! server of the test's own (its "new build" the same binary) is given a
//! second tab, a split, options and programs that keep writing, then
//! upgraded; it must keep its pid, every tab, pane, layout and option, and
//! every program running untouched, still its child, still writing, and the
//! terminal attached must stay attached, its keys still reaching the panes.

use crate::common;
use crate::native::NativeClient;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::TestServer;
use common::frontend::{TestFrontend, refused};
use common::stand_in::Release;
use serde_json::Value;
use switchboard::mux::native::wire::{FromNative, Viewing};
use switchboard::mux::proto::{self, ClientMsg};
use switchboard_protocol::action::{Outcome, Target, names};
use switchboard_protocol::frontend::{Frontend, Wanted};
use switchboard_protocol::restart::{Restart, RestartStage, RestartState};
use switchboard_protocol::server::{Change, Reply};
use switchboard_protocol::state::{Holds, Part};

/// A program that says its pid, then writes a tick every 100ms.
const TICKER: &str = "echo pid=$$; i=0; while :; do echo tick$i; i=$((i+1)); sleep 0.1; done";

/// The highest tick in a pane's text.
fn last_tick(text: &str) -> Option<u64> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter_map(|w| w.strip_prefix("tick")?.parse().ok())
        .max()
}

/// What a test compares before and after: each session's tabs, in order,
/// with their ids, names, options and whether current or zoomed, and each
/// pane's id, program, size and options.
fn shape(list: &Value) -> Value {
    let sessions: Vec<Value> = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let tabs: Vec<Value> = s["tabs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| {
                    let panes: Vec<Value> = t["panes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|p| {
                            serde_json::json!([
                                p["id"],
                                p["pid"],
                                p["cols"],
                                p["rows"],
                                p["active"],
                                p["options"]
                            ])
                        })
                        .collect();
                    serde_json::json!([
                        t["id"],
                        t["name"],
                        t["current"],
                        t["zoomed"],
                        t["options"],
                        panes
                    ])
                })
                .collect();
            serde_json::json!([s["name"], tabs])
        })
        .collect();
    Value::Array(sessions)
}

/// Every pane's program's pid.
fn pids(list: &Value) -> Vec<u32> {
    list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["tabs"].as_array().unwrap().iter())
        .flat_map(|t| t["panes"].as_array().unwrap().iter())
        .map(|p| p["pid"].as_u64().expect("a pane's pid") as u32)
        .collect()
}

/// A process's parent, as `ps` says.
fn parent_of(pid: u32) -> Option<u32> {
    let out = std::process::Command::new("ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// Waits until a pane has written a tick past `after`.
fn wait_tick(server: &TestServer, pane: &str, after: u64) -> u64 {
    let deadline = common::deadline(Duration::from_secs(10));
    loop {
        let text = server.ok(&["capture-pane", "-t", pane, "-S", "-200"]);
        if let Some(n) = last_tick(&text).filter(|n| *n > after) {
            return n;
        }
        assert!(
            Instant::now() < deadline,
            "{pane} wrote no tick past {after}:\n{text}\nserver log: {}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// As the macOS app leaves one it started, until a terminal attaches.
#[test]
fn a_server_no_terminal_has_attached_to_restarts_on_the_new_build() {
    let server = TestServer::start();
    let pid = server.pid();
    assert_eq!(pids(&server.list()), Vec::<u32>::new());
    let said = server.ok(&["upgrade"]);
    assert!(said.contains("keeping 0 panes in 0 tabs"), "{said}");
    assert_eq!(server.pid(), pid);
    server.attach(100, 30).wait_text("$");
}

#[test]
fn an_upgrade_keeps_every_pane_running_and_the_server_its_pid() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let out = server.ok(&["new-tab", "-n", "ticker", "--", "sh", "-c", TICKER]);
    let mut ids = out.split_whitespace();
    let (tab, ticker) = (
        ids.next().unwrap().to_string(),
        ids.next().unwrap().to_string(),
    );
    let beside = server
        .ok(&["split", "-t", &ticker, "-R", "-d", "--", "sh", "-c", TICKER])
        .trim()
        .to_string();
    server.ok(&["set", "-t", &tab, "@tab_note", "kept across"]);
    server.ok(&["set", "-t", &beside, "@mine", "too"]);
    client.wait_text("tick3");
    let before = server.list();
    let server_pid = server.pid().unwrap();
    for pid in pids(&before) {
        assert_eq!(
            parent_of(pid),
            Some(server_pid),
            "{pid} is the server's child"
        );
    }
    let ticked = last_tick(&server.ok(&["capture-pane", "-t", &ticker])).unwrap();
    // A paste begun, which the server holds for its end, and a frame half
    // sent as the server hands over: the rest of both follows once it has,
    // and the new build reads them whole.
    client.type_text("\x1b[200~hello");
    let typed = proto::encode_client(&ClientMsg::Input(b"world\x1b[201~ carried over".to_vec()));
    client.write_raw(&typed[..3]);

    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    assert!(out.contains("restarted"), "{out}");
    assert!(out.contains("keeping 3 panes in 2 tabs"), "{out}");
    client.write_raw(&typed[3..]);

    // The same process, every program in it its child as before, running.
    let after = server.list();
    assert_eq!(server.pid(), Some(server_pid));
    assert_eq!(
        shape(&after),
        shape(&before),
        "the same tabs, panes and options"
    );
    for pid in pids(&after) {
        assert!(alive(pid), "{pid} still runs");
        assert_eq!(
            parent_of(pid),
            Some(server_pid),
            "{pid} is still the server's child"
        );
    }
    assert!(
        !server.state.join("handover.json").exists(),
        "the handover is removed once read"
    );
    // Each goes on writing, from where it was: what it showed is there too.
    let text = server.ok(&["capture-pane", "-t", &ticker, "-S", "-200"]);
    assert!(text.contains("pid="), "what it showed came back: {text}");
    wait_tick(&server, &ticker, ticked);
    wait_tick(&server, &beside, ticked);

    // The terminal attached before is still attached, drawn to by the new
    // build, its keys (the one half sent too) reaching the pane in front,
    // whose terminal echoes them, and its resizes taken.
    client.wait_for("ticks on the terminal attached before", |s| {
        s.iter().any(|l| last_tick(l).is_some_and(|n| n > ticked))
    });
    client.wait_text("helloworld carried over");
    assert!(client.exit.is_none(), "it was never told to end");
    client.resize(90, 30);
    let deadline = common::deadline(Duration::from_secs(10));
    while server.list()["sessions"][0]["tabs"][1]["panes"][0]["cols"]
        == before["sessions"][0]["tabs"][1]["panes"][0]["cols"]
    {
        assert!(Instant::now() < deadline, "the resize wasn't taken");
        std::thread::sleep(Duration::from_millis(50));
    }

    // A terminal attaching now sees it all.
    let mut fresh = server.attach(100, 30);
    fresh.wait_for("ticks on a terminal attached after", |s| {
        s.iter().any(|l| last_tick(l).is_some_and(|n| n > ticked))
    });
    // And a pane started now is numbered after every one there has been,
    // one closed before the upgrade too.
    let gone = server
        .ok(&["split", "-t", &beside, "-d"])
        .trim()
        .to_string();
    server.ok(&["kill-pane", "-t", &gone]);
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}");
    let (_, pane) = server
        .ok(&["new-tab", "-d"])
        .split_once(' ')
        .map(|(t, p)| (t.to_string(), p.trim().to_string()))
        .unwrap();
    let n = |id: &str| id.trim_start_matches('%').parse::<u32>().unwrap();
    assert!(n(&pane) > n(&gone), "{pane} after {gone}");
    // An upgrade again goes as well.
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    assert_eq!(server.pid(), Some(server_pid));
    let again = server.list();
    assert_eq!(pids(&again).len(), 4);

    // M-p's action, with nothing to build and the same binary on disk,
    // says so in the terminal used last and restarts nothing.
    server.ok(&["press", "upgrade"]);
    fresh.wait_text("Already on the latest build");
    assert_eq!(server.log().matches("Switchboard restarted on").count(), 3);
    assert_eq!(server.pid(), Some(server_pid));
    assert_eq!(pids(&server.list()), pids(&again));
    assert!(client.exit.is_none());
}

/// Puts a copy of the test's binary at `to` and runs it once: a file
/// just written can take longer than the restart's check allows to run
/// the first time (a security agent looks at it, or a busy disk pages it
/// in), and the check refusing it would fail the test.
fn copy_of_bin(to: &std::path::Path) {
    std::fs::copy(common::BIN, to).unwrap();
    let ran = std::process::Command::new(to)
        .arg("--version")
        .output()
        .unwrap();
    assert!(ran.status.success());
}

/// Waits for the message a restart leaves, failing with the server's log,
/// which says why a restart was refused once the message saying so is gone.
fn wait_restarted(server: &TestServer, client: &mut common::TestClient) {
    // A restart writes and runs a binary of 100MB or so, twice when it
    // builds first, each new file looked at by a security agent where
    // there is one.
    let deadline = common::deadline(Duration::from_secs(30));
    while !client
        .screen()
        .iter()
        .any(|l| l.contains("Switchboard restarted on"))
    {
        assert!(
            Instant::now() < deadline,
            "the restart's message didn't show; the server's log:\n{}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // Put away, so the next restart's wait doesn't take this one's message
    // for its own: a press says nothing in a box while the status line or
    // the sidebar shows the build.
    client.send(b"\x1b");
    client.wait_for("the restart's message put away", |s| {
        !s.iter().any(|l| l.contains("Switchboard restarted on"))
    });
}

/// A stand-in for cargo that "builds" `$1` into the target directory it is
/// given, saying where as cargo's JSON does, or fails as cargo does when
/// the checkout holds `broken`.
const CARGO: &str = r#"#!/bin/sh
echo "$*" > "$CARGO_TARGET_DIR/args"
if [ -e during ]; then sh during 2>during.err || { touch during.failed; exit 1; }; fi
if [ -e broken ]; then
  echo "   Compiling switchboard v0.0.0" >&2
  echo "error: could not compile \`switchboard\` (bin \"switchboard\") due to 1 previous error" >&2
  exit 101
fi
if [ -e new ]; then
  rm -f "$CARGO_TARGET_DIR/switchboard"
  cp "$(cat new)" "$CARGO_TARGET_DIR/switchboard"
fi
echo "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"switchboard\",\"kind\":[\"bin\"]},\"executable\":\"$CARGO_TARGET_DIR/switchboard\"}"
echo "{\"reason\":\"build-finished\",\"success\":true}"
"#;

#[test]
fn m_p_restarts_only_on_a_new_binary() {
    let (server, bin) = TestServer::start_from_copy();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let server_pid = server.pid().unwrap();

    // With nothing to build: the same binary says so, another one in its
    // place is restarted on.
    server.ok(&["press", "upgrade"]);
    client.wait_text("Already on the latest build");
    std::fs::remove_file(&bin).unwrap();
    copy_of_bin(&bin);
    server.ok(&["press", "upgrade"]);
    wait_restarted(&server, &mut client);
    assert_eq!(server.pid(), Some(server_pid));
    assert!(client.exit.is_none());
}

#[test]
fn m_p_builds_the_checkout_and_installs_it_before_restarting() {
    let dir = common::TempDir::new("sbc");
    let checkout = dir.path().join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join("Cargo.toml"), "").unwrap();
    let (server, bin) = TestServer::start_from_copy_with_env(&[(
        "SWITCHBOARD_CHECKOUT",
        checkout.to_str().unwrap(),
    )]);
    // Not a clone of yours: built only once trusted-dirs lists it.
    let trusted = server.home.join(".config/switchboard/trusted-dirs");
    std::fs::create_dir_all(trusted.parent().unwrap()).unwrap();
    std::fs::write(&trusted, format!("{}\n", checkout.display())).unwrap();
    // No sidebar for the build row to show in, so each step is said in a box.
    common::write_settings(&server.home, serde_json::json!({"sidebar": false}));
    let target = checkout.join("target");
    std::fs::create_dir_all(&target).unwrap();
    common::stand_in::install(
        &server.home.join("bin/cargo"),
        &CARGO.replace("$CARGO_TARGET_DIR", target.to_str().unwrap()),
    );
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    client.wait_for("the sidebar gone", |_| {
        server.list()["sessions"][0]["sidebar"]["columns"] == 0
    });
    let server_pid = server.pid().unwrap();

    // A binary put in place by hand since the server started is the latest:
    // restarted on with nothing built over it.
    std::fs::remove_file(&bin).unwrap();
    copy_of_bin(&bin);
    server.ok(&["press", "upgrade"]);
    wait_restarted(&server, &mut client);
    assert!(!target.join("args").exists(), "cargo wasn't run");

    // A binary gone from the server's path is built again, not taken for
    // one put there by hand.
    std::fs::remove_file(&bin).unwrap();
    std::fs::write(checkout.join("new"), common::BIN).unwrap();
    server.ok(&["press", "upgrade"]);
    wait_restarted(&server, &mut client);
    assert!(target.join("args").exists(), "the checkout was built");
    assert!(bin.exists(), "the build is in its place again");
    std::fs::remove_file(target.join("args")).unwrap();
    std::fs::remove_file(checkout.join("new")).unwrap();

    // A build that fails says so, and nothing changes.
    std::fs::write(checkout.join("broken"), "").unwrap();
    server.ok(&["press", "upgrade"]);
    client.wait_text("The build failed");
    assert_eq!(
        std::fs::read_to_string(target.join("args")).unwrap().trim(),
        "build --release --locked --message-format=json-render-diagnostics"
    );
    std::fs::remove_file(checkout.join("broken")).unwrap();

    // A build the same as the binary the server runs: nothing to restart on.
    std::fs::write(checkout.join("new"), common::BIN).unwrap();
    server.ok(&["press", "upgrade"]);
    client.wait_text("Already on the latest build");

    // A build that can't take over is put in place, then refused; pressed
    // again, the checkout is built again rather than the refused build
    // taken for one put there by hand.
    let refused = dir.path().join("refused");
    common::stand_in::install(
        &refused,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = server ]; then echo 99; else exec {} \"$@\"; fi\n",
            common::BIN
        ),
    );
    std::fs::write(checkout.join("new"), refused.to_str().unwrap()).unwrap();
    server.ok(&["press", "upgrade"]);
    client.wait_text("format 99");
    std::fs::remove_file(target.join("args")).unwrap();

    // A build that differs is put in place of the server's binary, then
    // restarted on.
    let wrapper = dir.path().join("wrapper");
    common::stand_in::install(
        &wrapper,
        &format!("#!/bin/sh\nexec {} \"$@\"\n", common::BIN),
    );
    std::fs::write(checkout.join("new"), wrapper.to_str().unwrap()).unwrap();
    server.ok(&["press", "upgrade"]);
    wait_restarted(&server, &mut client);
    assert!(target.join("args").exists(), "the checkout was built again");
    assert_eq!(
        std::fs::read(&bin).unwrap(),
        std::fs::read(&wrapper).unwrap(),
        "the build is in place of the server's binary"
    );
    assert_eq!(server.pid(), Some(server_pid));
    assert!(client.exit.is_none());
}

/// What cargo writes at the top of a target directory.
const CARGO_TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by cargo.\n";

/// A server started from a copy in a folder cargo marks as its target
/// directory, with a checkout to build whose stand-in cargo "builds" the
/// test's own binary; gives the server, its binary, the checkout's target
/// and the temporary folder holding the checkout.
fn in_a_shared_target_dir() -> (
    TestServer,
    std::path::PathBuf,
    std::path::PathBuf,
    common::TempDir,
) {
    let dir = common::TempDir::new("sbc");
    let checkout = dir.path().join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join("Cargo.toml"), "").unwrap();
    let (server, bin) = TestServer::start_from_copy_with_env(&[(
        "SWITCHBOARD_CHECKOUT",
        checkout.to_str().unwrap(),
    )]);
    std::fs::write(bin.parent().unwrap().join("CACHEDIR.TAG"), CARGO_TAG).unwrap();
    let trusted = server.home.join(".config/switchboard/trusted-dirs");
    std::fs::create_dir_all(trusted.parent().unwrap()).unwrap();
    std::fs::write(&trusted, format!("{}\n", checkout.display())).unwrap();
    let target = checkout.join("target");
    std::fs::create_dir_all(&target).unwrap();
    common::stand_in::install(
        &server.home.join("bin/cargo"),
        &CARGO.replace("$CARGO_TARGET_DIR", target.to_str().unwrap()),
    );
    std::fs::write(checkout.join("new"), common::BIN).unwrap();
    (server, bin, target, dir)
}

#[test]
fn m_p_moves_a_server_off_a_shared_cargo_target_directory() {
    let (server, bin, target, _dir) = in_a_shared_target_dir();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let server_pid = server.pid().unwrap();

    // With no installed build, the restart lands on a copy in the cache,
    // the build put there.
    server.ok(&["press", "upgrade"]);
    wait_restarted(&server, &mut client);
    assert!(target.join("args").exists(), "the checkout was built");
    let copy = server.home.join(".cache/switchboard/build/switchboard");
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        std::fs::read(common::BIN).unwrap(),
        "the build is in the cache's copy"
    );
    std::fs::remove_file(target.join("args")).unwrap();

    // Another worktree's build written over the target directory's file no
    // longer reaches the restart: the server runs from the copy.
    std::fs::remove_file(&bin).unwrap();
    common::stand_in::install(
        &bin,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = server ]; then echo 99; else exec {} \"$@\"; fi\n",
            common::BIN
        ),
    );
    server.ok(&["press", "upgrade"]);
    client.wait_text("Already on the latest build");
    assert!(target.join("args").exists(), "the checkout was built");
    assert!(!client.screen().iter().any(|l| l.contains("format 99")));
    assert_eq!(server.pid(), Some(server_pid));
    assert!(client.exit.is_none());
}

#[test]
fn m_p_moves_a_server_off_a_target_directory_onto_the_installed_build() {
    let (mut server, _bin, target, _dir) = in_a_shared_target_dir();
    let installed = server.home.join(".local/bin/switchboard");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    copy_of_bin(&installed);
    // Installed before the server started: the build goes there.
    server.restart();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let server_pid = server.pid().unwrap();

    server.ok(&["press", "upgrade"]);
    wait_restarted(&server, &mut client);
    assert!(target.join("args").exists(), "the checkout was built");
    assert!(
        !server.home.join(".cache/switchboard/build").exists(),
        "no copy was made in the cache"
    );
    assert_eq!(server.pid(), Some(server_pid));
    assert!(client.exit.is_none());
}

#[test]
fn a_build_that_cant_take_over_is_refused_and_nothing_changes() {
    let (server, bin) = TestServer::start_from_copy();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let ticker = server
        .ok(&["new-tab", "--", "sh", "-c", TICKER])
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_string();
    client.wait_text("tick2");
    let before = server.list();

    // Another build in its place (the copy a link to the test's binary,
    // which is left alone), one that takes over in another format.
    std::fs::remove_file(&bin).unwrap();
    Release::new("9.9.9").handover(99).install(&bin);
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        err.contains("format 99") && err.contains("goes on as it was"),
        "{err}"
    );

    // One from before upgrades, which doesn't know the question.
    Release::new("0.1.0").install(&bin);
    let (code, _, err) = server.run(&["upgrade"]);
    assert_eq!(code, 1);
    assert!(err.contains("before upgrades"), "{err}");

    // Nothing stopped: the same tabs, programs and terminal.
    let after = server.list();
    assert_eq!(shape(&after), shape(&before));
    for pid in pids(&after) {
        assert!(alive(pid), "{pid} still runs");
    }
    let ticked = last_tick(&server.ok(&["capture-pane", "-t", &ticker])).unwrap();
    wait_tick(&server, &ticker, ticked);
    client.wait_for("ticks after the refusal", |s| {
        s.iter().any(|l| last_tick(l).is_some_and(|n| n > ticked))
    });
    assert!(client.exit.is_none(), "the terminal stays attached");
}

#[test]
fn a_picture_given_before_an_upgrade_is_drawn_as_sixel_after_it() {
    let (server, bin) = TestServer::start_from_copy();
    common::write_settings(&server.home, serde_json::json!({"image_protocol": "sixel"}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    // A cell of 13 by 25 pixels, as the terminal answered once asked.
    client.wait_sent("the terminal asked for its cell", b"\x1b[16t");
    client.send(b"\x1b[6;25;13t");
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    server.ok(&["set", "-t", &pane, "@allow_passthrough", "1"]);
    let (line, col) = server.show_picture(&mut client, &pane);
    let at = format!("\x1b[{};{}H\x1bP0;1;0q\"1;1;52;48", line + 1, col + 1);
    client.wait_sent("the picture drawn", at.as_bytes());

    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    // The program gave the picture once, before: the new build knows it,
    // and the cell its terminal said, and draws it for a terminal
    // attaching now, which says nothing of its cell.
    let mut fresh = server.attach(100, 30);
    fresh.wait_sent("the picture drawn after the upgrade", at.as_bytes());
    fresh.detach();

    // M-p's restart, which builds first (the test's server has no
    // checkout to build) and restarts on the binary put in place since,
    // hands the picture on the same way.
    std::fs::remove_file(&bin).unwrap();
    copy_of_bin(&bin);
    server.ok(&["press", "upgrade"]);
    wait_restarted(&server, &mut client);
    let mut third = server.attach(100, 30);
    third.wait_sent("the picture drawn after M-p's restart", at.as_bytes());
}

#[test]
fn the_new_binary_says_its_version_whatever_its_file_is_called() {
    let dir = common::TempDir::new("sbv");
    let new = dir.path().join(".switchboard.new-1");
    std::fs::copy(common::BIN, &new).unwrap();
    let said = switchboard::update::install::says_version(&new).unwrap();
    assert!(said.starts_with(env!("CARGO_PKG_VERSION")), "{said}");
}

#[test]
fn m_p_restarts_a_target_directory_server_on_a_build_installed_since_as_it_is() {
    let (server, _bin, target, _dir) = in_a_shared_target_dir();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    // Another worktree's build installed after the server started.
    let installed = server.home.join(".local/bin/switchboard");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    copy_of_bin(&installed);
    let before = std::fs::metadata(&installed).unwrap().modified().unwrap();

    server.ok(&["press", "upgrade"]);
    wait_restarted(&server, &mut client);
    assert!(!target.join("args").exists(), "nothing was built over it");
    assert_eq!(
        std::fs::metadata(&installed).unwrap().modified().unwrap(),
        before
    );
    assert!(client.exit.is_none());
}

/// Runs git in `dir`, failing the test when it fails.
fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
        // None of the config of the person running the tests (signing, hooks).
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Whether the screen says `text`, a box's wrapped lines read as one.
fn says(client: &mut common::TestClient, text: &str) -> bool {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let screen = client
        .screen()
        .iter()
        // A box's borders and shadow are box-drawing and block characters.
        .map(|l| l.replace(|c| ('\u{2500}'..='\u{259f}').contains(&c), " "))
        .collect::<Vec<_>>()
        .join(" ");
    words(&screen).contains(&words(text))
}

#[test]
fn m_p_brings_the_main_clone_up_to_date_and_builds_it() {
    let dir = common::TempDir::new("sbm");
    let origin = dir.path().join("origin.git");
    let main = dir.path().join("main");
    let other = dir.path().join("other");
    git(
        dir.path(),
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        dir.path(),
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    std::fs::write(other.join("Cargo.toml"), "").unwrap();
    std::fs::write(other.join(".gitignore"), "target\nnew\n").unwrap();
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "one"]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    git(
        dir.path(),
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            main.to_str().unwrap(),
        ],
    );
    let (server, bin) = TestServer::start_from_copy_with_env(&[
        ("SWITCHBOARD_MAIN_CLONE", main.to_str().unwrap()),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
    ]);
    let trusted = server.home.join(".config/switchboard/trusted-dirs");
    std::fs::create_dir_all(trusted.parent().unwrap()).unwrap();
    std::fs::write(&trusted, format!("{}\n", main.display())).unwrap();
    // No sidebar for the build row to show in, so each step is said in a box.
    common::write_settings(&server.home, serde_json::json!({"sidebar": false}));
    let target = main.join("target");
    std::fs::create_dir_all(&target).unwrap();
    common::stand_in::install(
        &server.home.join("bin/cargo"),
        &CARGO.replace("$CARGO_TARGET_DIR", target.to_str().unwrap()),
    );
    let wrapper = |name: &str| {
        let path = dir.path().join(name);
        common::stand_in::install(
            &path,
            &format!("#!/bin/sh\n# {name}\nexec {} \"$@\"\n", common::BIN),
        );
        path
    };
    let mut client = server.attach(160, 40);
    client.wait_text("$");
    client.wait_for("the sidebar gone", |_| {
        server.list()["sessions"][0]["sidebar"]["columns"] == 0
    });

    // Uncommitted changes: said, and nothing built.
    std::fs::write(main.join("file"), "").unwrap();
    server.ok(&["press", "upgrade"]);
    let deadline = common::deadline(Duration::from_secs(10));
    while !says(&mut client, "has uncommitted changes; commit or stash them") {
        assert!(Instant::now() < deadline, "{:?}", client.screen());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!target.join("args").exists(), "cargo wasn't run");
    std::fs::remove_file(main.join("file")).unwrap();

    // A build that says it was made from `commit`, as a tab's landing
    // installs one.
    let built_from = |name: &str, commit: &str| {
        let path = dir.path().join(name);
        common::stand_in::install(
            &path,
            &format!(
                "#!/bin/sh\n# {name}\nif [ \"$1\" = --version ]; then echo 'switchboard 0.0.0 ({commit})'; else exec {} \"$@\"; fi\n",
                common::BIN
            ),
        );
        path
    };
    let install_by_hand = |build: &std::path::Path, at: &std::path::Path| {
        let _ = std::fs::remove_file(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::copy(build, at).unwrap();
    };
    let wait_says = |client: &mut common::TestClient, text: &str| {
        let deadline = common::deadline(Duration::from_secs(30));
        while !says(client, text) {
            assert!(
                Instant::now() < deadline,
                "{:?}\n{}",
                client.screen(),
                server.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    // Behind origin, with a build a tab installed since the server started
    // that main has moved on from: fast-forwarded, then built over it and
    // restarted on in the one press, not restarted on as it is.
    let one = git(&main, &["rev-parse", "--short=12", "HEAD"]);
    install_by_hand(&built_from("older", &one), &bin);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "two"]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    std::fs::write(main.join("new"), wrapper("first").to_str().unwrap()).unwrap();
    server.ok(&["press", "upgrade"]);
    wait_says(&mut client, "It was built for this restart.");
    wait_restarted(&server, &mut client);
    assert_eq!(git(&main, &["log", "-1", "--format=%s"]), "two");
    assert!(target.join("args").exists(), "the main clone was built");
    assert_eq!(
        std::fs::read(&bin).unwrap(),
        std::fs::read(dir.path().join("first")).unwrap()
    );
    std::fs::remove_file(target.join("args")).unwrap();

    // The server now runs the test's binary through that build, from a
    // cargo target directory, so its restarts go to the installed build.
    // One installed since that was made from main as it now is: restarted
    // on as it is, with nothing built over it.
    let installed = server.home.join(".local/bin/switchboard");
    let two = git(&main, &["rev-parse", "--short=12", "HEAD"]);
    let latest = built_from("latest", &two);
    install_by_hand(&latest, &installed);
    server.ok(&["press", "upgrade"]);
    wait_says(&mut client, "It was already built, so nothing was built.");
    wait_restarted(&server, &mut client);
    assert!(!target.join("args").exists(), "cargo wasn't run");
    assert_eq!(
        std::fs::read(&installed).unwrap(),
        std::fs::read(&latest).unwrap()
    );

    // An origin that can't be reached: an installed build behind the clone
    // is built over from the clone as it is, and said after the restart's
    // message.
    std::fs::rename(&origin, dir.path().join("gone.git")).unwrap();
    install_by_hand(&built_from("behind", &one), &installed);
    std::fs::write(main.join("new"), wrapper("second").to_str().unwrap()).unwrap();
    server.ok(&["press", "upgrade"]);
    wait_says(&mut client, "(couldn't fetch origin:");
    assert!(target.join("args").exists(), "the main clone was built");
    assert_eq!(
        std::fs::read(&installed).unwrap(),
        std::fs::read(dir.path().join("second")).unwrap()
    );
}

#[test]
fn m_p_says_when_main_moved_on_while_it_built() {
    let dir = common::TempDir::new("sbo");
    let origin = dir.path().join("origin.git");
    let main = dir.path().join("main");
    let other = dir.path().join("other");
    let landing = dir.path().join("landing");
    let path = |p: &std::path::Path| p.to_str().unwrap().to_string();
    git(
        dir.path(),
        &["init", "-q", "--bare", "-b", "main", &path(&origin)],
    );
    git(dir.path(), &["clone", "-q", &path(&origin), &path(&other)]);
    std::fs::write(other.join("Cargo.toml"), "").unwrap();
    std::fs::write(other.join(".gitignore"), "target\nnew\nduring*\n").unwrap();
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "one"]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    git(dir.path(), &["clone", "-q", &path(&origin), &path(&main)]);
    let (server, _bin) = TestServer::start_from_copy_with_env(&[
        ("SWITCHBOARD_MAIN_CLONE", main.to_str().unwrap()),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
    ]);
    let trusted = server.home.join(".config/switchboard/trusted-dirs");
    std::fs::create_dir_all(trusted.parent().unwrap()).unwrap();
    std::fs::write(&trusted, format!("{}\n", main.display())).unwrap();
    let target = main.join("target");
    std::fs::create_dir_all(&target).unwrap();
    common::stand_in::install(
        &server.home.join("bin/cargo"),
        &CARGO.replace("$CARGO_TARGET_DIR", target.to_str().unwrap()),
    );
    let mut client = server.attach(160, 40);
    client.wait_text("$");
    let wait_says = |client: &mut common::TestClient, text: &str| {
        let deadline = common::deadline(Duration::from_secs(30));
        while !says(client, text) {
            // The stand-in landing failing fails the build: said at once.
            assert!(
                !main.join("during.failed").exists(),
                "the stand-in landing failed: {}",
                std::fs::read_to_string(main.join("during.err")).unwrap_or_default()
            );
            assert!(
                Instant::now() < deadline,
                "{:?}\n{}",
                client.screen(),
                server.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    // Main lands "three" after the clone last fetched, and a tab lands
    // "four" while the clone, brought up to "three", builds: restarted on
    // the build, which says main moved on rather than passing for main.
    git(&other, &["commit", "-q", "--allow-empty", "-m", "three"]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    git(
        &main,
        &["worktree", "add", "-q", "--detach", &path(&landing)],
    );
    std::fs::write(
        main.join("during"),
        format!(
            "cd {landing} && git checkout -q --detach origin/main && git -c user.name=t -c user.email=t@t commit -q --allow-empty -m four && git push -q origin HEAD:main\n",
            landing = path(&landing)
        ),
    )
    .unwrap();
    let build = dir.path().join("build");
    common::stand_in::install(&build, &format!("#!/bin/sh\nexec {} \"$@\"\n", common::BIN));
    std::fs::write(main.join("new"), build.to_str().unwrap()).unwrap();
    server.ok(&["press", "upgrade"]);
    wait_says(
        &mut client,
        "It was built for this restart. Main moved on while it built: restart again for 1 newer commit.",
    );
    wait_restarted(&server, &mut client);
    assert_eq!(git(&main, &["log", "-1", "--format=%s"]), "three");
    let log = server.log();
    assert!(
        log.contains("origin/main was ") && log.contains("after the fetch"),
        "{log}"
    );
    assert!(log.contains("building "), "{log}");
    assert!(log.contains("says it was made from"), "{log}");
    assert!(
        log.contains("main moved on by 1 commit while it built"),
        "{log}"
    );
}

/// A stand-in cargo that builds slowly, a crate every few tenths of a
/// second, as `CARGO` does otherwise.
const SLOW_CARGO: &str = r#"#!/bin/sh
echo "$*" > "$CARGO_TARGET_DIR/args"
for n in 1 2 3 4 5 6 7 8 9 10 11 12; do
  echo "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"crate$n\",\"kind\":[\"lib\"]},\"executable\":null}"
  sleep "$(cat pace 2>/dev/null || echo 0.4)"
done
if [ -e broken ]; then
  echo "error[E0308]: mismatched types" >&2
  echo "  --> src/x.rs:1:1" >&2
  exit 101
fi
rm -f "$CARGO_TARGET_DIR/switchboard"
cp "$(cat new)" "$CARGO_TARGET_DIR/switchboard"
echo "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"switchboard\",\"kind\":[\"bin\"]},\"executable\":\"$CARGO_TARGET_DIR/switchboard\"}"
"#;

/// The screen's row holding `text`, and the column it starts at, 1-based
/// for a mouse report.
fn spot(screen: &[String], text: &str) -> Option<(usize, usize)> {
    screen
        .iter()
        .enumerate()
        .find_map(|(y, l)| l.find(text).map(|x| (l[..x].chars().count() + 1, y + 1)))
}

/// A server of a build from a checkout in `dir`, whose builds are
/// `SLOW_CARGO`'s.
fn building_slowly(dir: &Path) -> (TestServer, PathBuf) {
    let checkout = dir.join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join("Cargo.toml"), "").unwrap();
    let (server, _bin) = TestServer::start_from_copy_with_env(&[(
        "SWITCHBOARD_CHECKOUT",
        checkout.to_str().unwrap(),
    )]);
    common::write_settings(&server.home, serde_json::json!({ "tips": false }));
    let trusted = server.home.join(".config/switchboard/trusted-dirs");
    std::fs::create_dir_all(trusted.parent().unwrap()).unwrap();
    std::fs::write(&trusted, format!("{}\n", checkout.display())).unwrap();
    let target = checkout.join("target");
    std::fs::create_dir_all(&target).unwrap();
    common::stand_in::install(
        &server.home.join("bin/cargo"),
        &SLOW_CARGO.replace("$CARGO_TARGET_DIR", target.to_str().unwrap()),
    );
    (server, checkout)
}

/// The macOS app follows the restart over the core protocol, across it too,
/// and shows and hides its steps itself.
#[test]
fn the_app_is_sent_the_restart_as_it_goes() {
    let dir = common::TempDir::new("sbq");
    let (server, checkout) = building_slowly(dir.path());
    let mut native = NativeClient::attach_drawing_views(&server, 120, 30);
    native.wait("its tab", |c| c.on().is_some());
    let mut mac = TestFrontend::connect(&server, Frontend::Mac, &[Part::Restart]);
    let none = |p: &Holds| matches!(p, Holds::Restart { restart: None }).then_some(());
    mac.state("no restart", none);
    fn told(mac: &mut TestFrontend, what: &str, is_it: impl Fn(&RestartState) -> bool) -> Restart {
        mac.changed(what, |c| match c {
            Change::Whole {
                part: Holds::Restart { restart: Some(r) },
            } if is_it(&r.state) => Some(r.clone()),
            _ => None,
        })
    }
    fn is_at(stage: RestartStage) -> impl Fn(&RestartState) -> bool {
        move |s| matches!(s, RestartState::Going { stage: at, .. } if *at == stage)
    }
    let clear = names::CLEAR_FAILED_RESTART;
    let is_offered = |mac: &mut TestFrontend| {
        let on = Target::Nothing;
        let Reply::Offers { offers } = mac.ask(Wanted::Offers { on }) else {
            panic!("no offers");
        };
        offers.iter().any(|o| o.action == clear)
    };
    assert!(!is_offered(&mut mac));

    // A failed one says why, until it is cleared.
    std::fs::write(checkout.join("broken"), "").unwrap();
    server.ok(&["press", "upgrade"]);
    told(&mut mac, "the build", is_at(RestartStage::Build));
    let failed = told(&mut mac, "the failure", |s| {
        matches!(s, RestartState::Failed { .. })
    });
    let RestartState::Failed { cargo, lines, .. } = failed.state else {
        unreachable!()
    };
    assert!(cargo && lines.iter().any(|l| l.contains("mismatched types")));
    assert!(is_offered(&mut mac));
    let cleared = mac.run(clear, Target::Nothing, &[]);
    assert!(matches!(cleared, Outcome::Done(_)), "{cleared:?}");
    mac.changed("it cleared", |c| match c {
        Change::Whole { part } => none(part),
        _ => None,
    });
    refused(mac.run(clear, Target::Nothing, &[]));

    // One asked for where no sidebar shows it still says so in the app's.
    let mut narrow = server.attach(40, 30);
    narrow.wait_text("$");
    narrow.type_text("echo in''it\r");
    narrow.wait_text("init");
    server.ok(&["press", "upgrade"]);
    told(&mut mac, "the failure asked for elsewhere", |s| {
        matches!(s, RestartState::Failed { .. })
    });
    narrow.wait_text("The build failed");
    mac.run(clear, Target::Nothing, &[]);
    mac.changed("it cleared too", |c| match c {
        Change::Whole { part } => none(part),
        _ => None,
    });
    drop(narrow);

    // Over the app's mission control, which covers its row, boxes say it.
    native.send(FromNative::Viewing(Some(Viewing {
        view: "tabs".into(),
        item: None,
        filter: None,
        others: Vec::new(),
        day: None,
    })));
    native.settle();
    let says = |c: &NativeClient, words: &str| format!("{:?}", c.boxes.shown).contains(words);
    server.ok(&["press", "upgrade"]);
    native.wait("the build in a box", |c| says(c, "Building Switchboard in"));
    native.wait("the failure in a box", |c| says(c, "The build failed"));
    told(&mut mac, "the failure under it", |s| {
        matches!(s, RestartState::Failed { .. })
    });
    mac.run(clear, Target::Nothing, &[]);
    mac.changed("it cleared again", |c| match c {
        Change::Whole { part } => none(part),
        _ => None,
    });
    native.key("Escape");
    native.wait("the box closed", |c| c.boxes.shown.is_empty());
    native.send(FromNative::Viewing(None));
    native.settle();

    // A second press is the app's to show the steps by, as hiding them is.
    std::fs::remove_file(checkout.join("broken")).unwrap();
    let wrapper = dir.path().join("wrapper");
    common::stand_in::install(
        &wrapper,
        &format!("#!/bin/sh\nexec {} \"$@\"\n", common::BIN),
    );
    std::fs::write(checkout.join("pace"), "0.6").unwrap();
    std::fs::write(checkout.join("new"), wrapper.to_str().unwrap()).unwrap();
    server.ok(&["press", "upgrade"]);
    told(&mut mac, "the build", is_at(RestartStage::Build));
    server.ok(&["press", "upgrade"]);
    server.ok(&["press", "hide-build-row"]);
    native.wait("its steps shown and hidden", |c| {
        c.told_to
            .ends_with(&["restart-steps".into(), "hide-build-row".into()])
    });
    assert!(native.boxes.shown.is_empty(), "no box of the server's");
    told(&mut mac, "the install", is_at(RestartStage::Install));
    told(&mut mac, "the restart", is_at(RestartStage::Restart));
    // On the same connection, from the new build, and gone after a while.
    let done = told(&mut mac, "the new build", |s| {
        matches!(s, RestartState::Done { .. })
    });
    assert!(done.steps.is_empty());
    mac.changed("its line gone", |c| match c {
        Change::Whole { part } => none(part),
        _ => None,
    });
}

#[test]
fn the_restart_builds_in_the_sidebars_row_without_blocking() {
    let dir = common::TempDir::new("sbc");
    let (server, checkout) = building_slowly(dir.path());
    let mut client = server.attach(120, 30);
    client.wait_text("$");

    // A failing build: the row says so in red until it is clicked, and
    // its steps then show cargo's error.
    std::fs::write(checkout.join("broken"), "").unwrap();
    server.ok(&["press", "upgrade"]);
    let screen = client.wait_text("Building");
    assert!(
        !screen.iter().any(|l| l.contains("Building Switchboard in")),
        "no box opens on the press: {screen:?}"
    );
    // Keys typed while it builds reach the pane.
    client.type_text("echo typed-while-building\r");
    client.wait_for("the typed line's output", |s| {
        s.iter()
            .filter(|l| l.contains("typed-while-building"))
            .count()
            >= 2
    });
    let screen = wait_long(&server, &mut client, "Build failed · click for why");
    assert!(!screen.iter().any(|l| l.contains("The build failed")));
    let (x, y) = spot(&screen, "Build failed").unwrap();
    client.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    let screen = client.wait_text("error[E0308]: mismatched types");
    assert!(
        screen
            .iter()
            .any(|l| l.contains("Keys still reach the tab")),
        "{screen:?}"
    );
    client.send(b"\x1b[<0;60;20M\x1b[<0;60;20m");
    client.wait_for("the steps closed and the row gone", |s| {
        !s.iter()
            .any(|l| l.contains("mismatched types") || l.contains("Build failed"))
    });
    std::fs::remove_file(checkout.join("broken")).unwrap();
    let counts = server.state.join("restart-build.json");
    assert!(!counts.exists(), "a failed build counts nothing");

    // A build that works: a click on its row, or a second press, opens
    // its steps, keys still reach the pane with them up, and after the
    // restart the row and the notifications say so.
    let wrapper = dir.path().join("wrapper");
    common::stand_in::install(
        &wrapper,
        &format!("#!/bin/sh\nexec {} \"$@\"\n", common::BIN),
    );
    // Slow enough that the steps are still up after the typing.
    std::fs::write(checkout.join("pace"), "1.5").unwrap();
    std::fs::write(checkout.join("new"), wrapper.to_str().unwrap()).unwrap();
    server.ok(&["press", "upgrade"]);
    let screen = client.wait_text("Building");
    let (x, y) = spot(&screen, "Building").unwrap();
    client.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    client.wait_text("Keys still reach the tab");
    client.type_text("echo with-steps-up\r");
    // The box covers the pane's top lines, so the pane itself is read.
    let deadline = common::deadline(Duration::from_secs(10));
    while server
        .ok(&["capture-pane"])
        .matches("with-steps-up")
        .count()
        < 2
    {
        assert!(Instant::now() < deadline, "the keys didn't reach the pane");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        client
            .screen()
            .iter()
            .any(|l| l.contains("Keys still reach the tab"))
    );
    client.send(b"\x1b[<0;60;20M\x1b[<0;60;20m");
    client.wait_for("the steps closed", |s| {
        !s.iter().any(|l| l.contains("Keys still reach the tab"))
    });
    server.ok(&["press", "upgrade"]);
    client.wait_text("Keys still reach the tab");
    wait_restarted(&server, &mut client);
    client.wait_text("✓ Restarted on");
    let screen = client.screen();
    assert_eq!(
        screen.iter().filter(|l| l.contains("Restarted on")).count(),
        1,
        "the row alone, no notification: {screen:?}"
    );
    let counts: Value = serde_json::from_str(&std::fs::read_to_string(&counts).unwrap()).unwrap();
    assert_eq!(counts[checkout.to_str().unwrap()], 13);
}

/// Waits for `text` on the screen as long as a slow stand-in build may
/// take on a busy computer.
fn wait_long(server: &TestServer, client: &mut common::TestClient, text: &str) -> Vec<String> {
    let deadline = common::deadline(Duration::from_secs(30));
    loop {
        let screen = client.screen();
        if screen.iter().any(|l| l.contains(text)) {
            return screen;
        }
        assert!(
            Instant::now() < deadline,
            "{text:?} didn't show: {screen:?}\nthe server's log:\n{}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

// Switchboard's clone, as src/dev.rs reads one, in `dir`, with its
// origin beside it and one commit, the build's: the clone and the commit.
fn switchboards_clone(dir: &Path) -> (PathBuf, String) {
    let origin = dir.join("origin.git");
    let main = dir.join("main");
    git(
        dir,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        dir,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            main.to_str().unwrap(),
        ],
    );
    git(&main, &["commit", "-q", "--allow-empty", "-m", "built"]);
    git(&main, &["push", "-q", "origin", "HEAD:main"]);
    let built = git(&main, &["rev-parse", "--short=12", "HEAD"]);
    // Switchboard's clone, as src/dev.rs reads one, since only a build of
    // it counts how far it is behind: its sources, and origin named as
    // GitHub's, git reaching it where it is.
    let github = "https://github.com/acme/switchboard.git";
    git(
        &main,
        &[
            "config",
            &format!("url.{}.insteadOf", origin.display()),
            github,
        ],
    );
    git(&main, &["config", "remote.origin.url", github]);
    std::fs::write(
        main.join("Cargo.toml"),
        "[package]\nname = \"switchboard\"\n",
    )
    .unwrap();
    for dir in ["assets/skills", "src/mux"] {
        std::fs::create_dir_all(main.join(dir)).unwrap();
    }
    (main, built)
}

// A landing that leaves the running build behind main says so in one
// notification, whose count a second landing updates rather than adding
// another, and whose menu leads with the restart on the latest main.
#[test]
fn a_landing_past_the_build_says_so_once_and_offers_the_restart() {
    let dir = common::TempDir::new("sbb");
    let (main, built) = switchboards_clone(dir.path());
    let server = TestServer::start_with_env(&[
        ("SWITCHBOARD_MAIN_CLONE", main.to_str().unwrap()),
        ("SWITCHBOARD_BUILT_FROM", &built),
    ]);
    let mut client = server.attach(200, 36);
    client.wait_text("$");
    let tab = server.list()["sessions"][0]["tabs"][0]["id"].to_string();
    let tab = tab.trim_matches('"').to_string();
    let land = |n: usize| {
        git(
            &main,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                &format!("landed {n}"),
            ],
        );
        git(&main, &["push", "-q", "origin", "HEAD:main"]);
        let hash = git(&main, &["rev-parse", "--short", "HEAD"]);
        server.ok(&[
            "set",
            "-t",
            &tab,
            "@tab_landed",
            &format!("{hash} main main /x"),
        ]);
    };
    land(1);
    // In mission control's Notifications view, whose rows are wide enough
    // for the whole line.
    client.type_text("\x1b ");
    client.wait_text("MISSION CONTROL");
    client.type_text("vnotifications\r");
    client.wait_text("Switchboard's main has 1 landing this build lacks");
    land(2);
    let screen = client.wait_text("Switchboard's main has 2 landings this build lacks");
    assert_eq!(
        screen
            .iter()
            .filter(|l| l.contains("this build lacks"))
            .count(),
        1,
        "one notification: {screen:#?}"
    );
    client.type_text("\r");
    let screen = client.wait_text("Dismiss it");
    let all = screen.join("\n");
    let row = |text: &str| {
        screen
            .iter()
            .position(|l| l.contains(text))
            .unwrap_or_else(|| panic!("{text} isn't shown: {all}"))
    };
    assert!(
        row("Restart Switchboard on the latest main") < row("Dismiss it"),
        "the restart first: {all}"
    );
    assert!(
        screen
            .iter()
            .any(|l| l.contains('›') && l.contains("Restart Switchboard on the latest main")),
        "chosen as the menu opens: {all}"
    );
}

// A PR the merge queue merges on GitHub moves nothing in the clone, nor
// does a push from another clone, and no tab says it landed: the count
// fetches origin itself, so the next one (the hour's, here a second's)
// finds the commits.
#[test]
fn main_moved_elsewhere_is_found_by_the_next_count() {
    let dir = common::TempDir::new("sbf");
    let (main, built) = switchboards_clone(dir.path());
    let other = dir.path().join("other");
    git(
        dir.path(),
        &[
            "clone",
            "-q",
            dir.path().join("origin.git").to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    let server = TestServer::start_with_env(&[
        ("SWITCHBOARD_MAIN_CLONE", main.to_str().unwrap()),
        ("SWITCHBOARD_BUILT_FROM", &built),
        ("SWITCHBOARD_BEHIND_EVERY", "1"),
    ]);
    let mut client = server.attach(200, 36);
    client.wait_text("$");
    for n in 1..=2 {
        git(
            &other,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                &format!("merged {n}"),
            ],
        );
    }
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    client.type_text("\x1b ");
    client.wait_text("MISSION CONTROL");
    client.type_text("vnotifications\r");
    client.wait_text("Switchboard's main has 2 landings this build lacks");
}

// `switchboard upgrade --latest` reaches the server as `upgrade-latest`
// (`upgrade::on_the_wire`), which the tests send as the binary does.
#[test]
fn upgrade_latest_is_only_for_switchboards_clone() {
    let server = TestServer::start();
    let (code, _, err) = server.ask(&["upgrade-latest"]);
    assert_eq!(code, 1);
    assert!(err.contains("is for developing Switchboard"), "{err}");
}

#[test]
fn upgrade_latest_builds_the_main_clone_and_says_what_happened() {
    let dir = common::TempDir::new("sbl");
    let origin = dir.path().join("origin.git");
    let main = dir.path().join("main");
    let other = dir.path().join("other");
    let path = |p: &std::path::Path| p.to_str().unwrap().to_string();
    git(
        dir.path(),
        &["init", "-q", "--bare", "-b", "main", &path(&origin)],
    );
    git(dir.path(), &["clone", "-q", &path(&origin), &path(&other)]);
    // Switchboard's sources, as `dev::is_switchboard_clone` reads them.
    std::fs::write(
        other.join("Cargo.toml"),
        "[package]\nname = \"switchboard\"\n",
    )
    .unwrap();
    for sub in ["assets/skills", "src/mux"] {
        std::fs::create_dir_all(other.join(sub)).unwrap();
        std::fs::write(other.join(sub).join("keep"), "").unwrap();
    }
    std::fs::write(
        other.join(".gitignore"),
        "target\nnew\nduring\nduring.err\ngo\n",
    )
    .unwrap();
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "one"]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    git(dir.path(), &["clone", "-q", &path(&origin), &path(&main)]);
    // Its origin GitHub's `switchboard`, fetched from the bare repository.
    let github = "https://github.com/o/switchboard.git";
    git(&main, &["remote", "set-url", "origin", github]);
    git(
        &main,
        &[
            "config",
            &format!("url.{}.insteadOf", path(&origin)),
            github,
        ],
    );
    let (server, bin) = TestServer::start_from_copy_with_env(&[
        ("SWITCHBOARD_MAIN_CLONE", main.to_str().unwrap()),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
    ]);
    let trusted = server.home.join(".config/switchboard/trusted-dirs");
    std::fs::create_dir_all(trusted.parent().unwrap()).unwrap();
    std::fs::write(&trusted, format!("{}\n", main.display())).unwrap();
    let target = main.join("target");
    std::fs::create_dir_all(&target).unwrap();
    common::stand_in::install(
        &server.home.join("bin/cargo"),
        &CARGO.replace("$CARGO_TARGET_DIR", target.to_str().unwrap()),
    );
    // Cargo "builds" the binary the server runs: nothing new.
    std::fs::copy(&bin, target.join("switchboard")).unwrap();
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let server_pid = server.pid().unwrap();
    let latest = || server.ask(&["upgrade-latest"]);

    // Uncommitted changes: said, and nothing built.
    std::fs::write(main.join("file"), "").unwrap();
    let (code, _, err) = latest();
    assert_eq!(code, 1);
    assert!(err.contains("has uncommitted changes"), "{err}");
    assert!(!target.join("args").exists(), "cargo wasn't run");
    std::fs::remove_file(main.join("file")).unwrap();

    // Off the default branch: said, and nothing built.
    git(&main, &["checkout", "-q", "-b", "side"]);
    let (code, _, err) = latest();
    assert_eq!(code, 1);
    assert!(err.contains("is on side, not main"), "{err}");
    assert!(!target.join("args").exists(), "cargo wasn't run");
    git(&main, &["checkout", "-q", "main"]);

    // Nothing new: said, and nothing restarted.
    let (code, out, err) = latest();
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Already on the latest build"), "{out}");
    assert!(target.join("args").exists(), "the main clone was built");
    assert_eq!(server.pid(), Some(server_pid));
    // Said on the screen too, should the command have gone; put away, so
    // the wait below takes only M-p's for its own.
    client.wait_text("Already on the latest build");
    client.send(b"\x1b");
    client.wait_for("the message put away", |s| {
        !s.iter().any(|l| l.contains("Already on the latest build"))
    });

    // A build under way (M-p's, waiting on `go`): refused.
    std::fs::write(
        main.join("during"),
        "while [ ! -e go ]; do sleep 0.05; done\n",
    )
    .unwrap();
    std::fs::remove_file(target.join("args")).unwrap();
    server.ok(&["press", "upgrade"]);
    let deadline = common::deadline(Duration::from_secs(10));
    while !target.join("args").exists() {
        assert!(Instant::now() < deadline, "{}", server.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    let (code, _, err) = latest();
    assert_eq!(code, 1);
    assert!(err.contains("building or restarting already"), "{err}");
    std::fs::write(main.join("go"), "").unwrap();
    client.wait_text("Already on the latest build");
    std::fs::remove_file(main.join("during")).unwrap();

    // A new commit on origin: brought in, built, and restarted on, the
    // new build saying so, every pane kept.
    git(&other, &["commit", "-q", "--allow-empty", "-m", "two"]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    let first = dir.path().join("first");
    common::stand_in::install(
        &first,
        &format!("#!/bin/sh\n# first\nexec {} \"$@\"\n", common::BIN),
    );
    std::fs::write(main.join("new"), first.to_str().unwrap()).unwrap();
    let (code, out, err) = latest();
    assert_eq!(code, 0, "{err}\n{}", server.log());
    assert!(out.contains("Switchboard restarted on"), "{out}");
    assert!(out.contains("It was built for this restart."), "{out}");
    assert_eq!(git(&main, &["log", "-1", "--format=%s"]), "two");
    assert_eq!(server.pid(), Some(server_pid));
    assert_eq!(std::fs::read(&bin).unwrap(), std::fs::read(&first).unwrap());
}

/// How many descriptors a process holds: its `/proc` entry where there is
/// one (Linux), else what `lsof` lists (macOS).
fn open_descriptors(pid: u32) -> usize {
    if let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) {
        return fds.count();
    }
    let out = std::process::Command::new("lsof")
        .args(["-n", "-P", "-p", &pid.to_string(), "-F", "f"])
        .output()
        .expect("lsof runs");
    assert!(out.status.success(), "lsof -p {pid} failed");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| {
            l.strip_prefix('f')
                .is_some_and(|n| n.parse::<u32>().is_ok())
        })
        .count()
}

/// A server, and one restarted in place, isn't held to macOS's 256
/// descriptors (its panes' programs inherit its limit, which shows it), and
/// restarts in place carry over only what they hand over, so its count of
/// descriptors stays where it was.
#[test]
fn restarts_in_place_keep_the_descriptors_flat_and_the_limit_raised() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pid = server.pid().unwrap();
    let upgrade = || {
        let (code, out, err) = server.run(&["upgrade"]);
        assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    };
    upgrade();
    let first = open_descriptors(pid);
    for _ in 0..6 {
        upgrade();
    }
    let after = open_descriptors(pid);
    // A connection or a lookup under way can come and go between counts,
    // one at most, but one descriptor carried over by any two restarts of
    // the six is three.
    assert!(after <= first + 1, "{first} descriptors, then {after}");

    let out = server.ok(&[
        "new-tab",
        "-n",
        "limit",
        "--",
        "sh",
        "-c",
        "echo limit=$(ulimit -n); sleep 600",
    ]);
    let pane = out.split_whitespace().nth(1).unwrap().to_string();
    let deadline = common::deadline(Duration::from_secs(10));
    let limit = loop {
        let text = server.ok(&["capture-pane", "-t", &pane]);
        if let Some(n) = text
            .split("limit=")
            .nth(1)
            .and_then(|r| r.split_whitespace().next())
        {
            break n.to_string();
        }
        assert!(Instant::now() < deadline, "no limit:\n{text}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        limit == "unlimited" || limit.parse::<u64>().unwrap() > 256,
        "the soft limit is {limit}"
    );
}

/// macos/build.sh standing in: a bundle that says its commit.
const BUILD_APP: &str = r#"#!/bin/sh
set -e
cd "$(dirname "$0")"
[ ! -e broken ] || { echo "main.swift:1:1: error: no such thing"; exit 1; }
mkdir -p build/Switchboard.app/Contents
printf '<key>SwitchboardCommit</key>\n<string>%s</string>' "$SWITCHBOARD_COMMIT" \
  > build/Switchboard.app/Contents/Info.plist
"#;

// A build from a clone has its app built from the commit it was made from,
// only when that commit changes the app, and says why when it can't.
#[test]
fn a_restart_builds_the_clones_app_when_it_changed() {
    let dir = common::TempDir::new("sbb");
    let (main, _) = switchboards_clone(dir.path());
    let commit = |file: &str, text: &str| {
        let file = main.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
        git(&main, &["add", "-A"]);
        git(&main, &["commit", "-q", "-m", "a change"]);
        git(&main, &["rev-parse", "--short=12", "HEAD"])
            .trim()
            .to_string()
    };
    let first = commit("macos/build.sh", BUILD_APP);
    let restart_at = |built: &str| {
        let (server, _bin) = TestServer::start_from_copy_with_env(&[
            ("SWITCHBOARD_MAIN_CLONE", main.to_str().unwrap()),
            ("SWITCHBOARD_BUILT_FROM", built),
            ("SWITCHBOARD_STATE_DIR", ""),
        ]);
        let trusted = server.home.join(".config/switchboard/trusted-dirs");
        std::fs::create_dir_all(trusted.parent().unwrap()).unwrap();
        std::fs::write(&trusted, format!("{}\n", main.display())).unwrap();
        let app = server.home.join("Applications/Switchboard.app/Contents");
        std::fs::create_dir_all(&app).unwrap();
        let app = app.join("Info.plist");
        std::fs::write(&app, app_of(&first)).unwrap();
        (server, app)
    };
    let app_says = |app: &std::path::Path, commit: &str| {
        std::fs::read_to_string(app).is_ok_and(|said| said == app_of(commit))
    };

    // The commit is built, whatever the clone has checked out since.
    let second = commit("macos/Sources/main.swift", "print(1)");
    let third = commit("macos/broken", "");
    let (server, app) = restart_at(&second);
    server.ok(&["upgrade"]);
    let deadline = common::deadline(Duration::from_secs(20));
    while !app_says(&app, &second) {
        assert!(Instant::now() < deadline, "the app wasn't built");
        std::thread::sleep(Duration::from_millis(50));
    }

    // One whose commit the clone lacks may be newer: only asking for the app
    // replaces it.
    let (server, app) = restart_at(&second);
    std::fs::write(&app, app_of("unknown")).unwrap();
    let update = |flag: &str| {
        let ran = server
            .binary(&["update", flag])
            .env("SWITCHBOARD_MAIN_CLONE", &main)
            .env("SWITCHBOARD_BUILT_FROM", &second)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{ran:?}");
    };
    update("--app-after-restart");
    assert!(app_says(&app, "unknown"));
    update("--app");
    assert!(app_says(&app, &second));

    // A clone without the server's own commit says so.
    let (server, _app) = restart_at("0123456789ab");
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    server.ok(&["upgrade"]);
    client.wait_text("The macOS app wasn't updated:");

    let (server, app) = restart_at(&third);
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    server.ok(&["upgrade"]);
    client.wait_text("The macOS app wasn't updated: the app didn't build");
    assert!(app_says(&app, &first));
}

fn app_of(commit: &str) -> String {
    format!("<key>SwitchboardCommit</key>\n<string>{commit}</string>")
}
