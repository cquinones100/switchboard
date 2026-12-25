//! A tab follows every PR its Claude session opens (src/tabs/prs.rs): a
//! stand-in Claude's hooks report two PRs opened from other branches and
//! another repository, and the tab lists them beside its branch's, its
//! label leading with the current one, the sidebar showing how many more;
//! "Show another of this tab's PRs" makes another current, which M-v then
//! opens; a merged one leaves the list once the tab has been in front, but
//! one it made, or looked at and worked on from its head branch, stays
//! current back on the default branch until other work; the
//! list survives a restart. GitHub is a stand-in on 127.0.0.1.

use crate::common;

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::frontend::TestFrontend;
use crate::native::NativeClient;
use common::TestServer;
use common::http::{Fake, Reply};
use serde_json::{Value, json};
use switchboard::mux::native::wire::{FromNative, Viewing};
use switchboard::mux::proto::ClientMsg;
use switchboard_protocol::action::{Outcome, Target, names};
use switchboard_protocol::frontend::{Frontend, Wanted};
use switchboard_protocol::server::Reply as CoreReply;
use switchboard_protocol::{ItemId, TabId, ViewId};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// Each PR's state by `owner/name#n`, which the test changes.
type States = Arc<Mutex<std::collections::HashMap<String, &'static str>>>;

/// GitHub: the branch `web-142`'s PR is acme/web-app#2040; every PR by its
/// number, in whichever repository the query names, in the state `states`
/// gives it.
fn github(states: States) -> Fake {
    Fake::github("test-token", move |request| {
        if request.path() != "/graphql" {
            return None;
        }
        let body = request.json();
        let text = body["query"].as_str().unwrap_or("").to_string();
        let states = states.lock().unwrap().clone();
        let pr = |repo: &str, number: u64| {
            let key = format!("{repo}#{number}");
            json!({
                "number": number, "url": format!("https://github.com/{repo}/pull/{number}"),
                "title": format!("Title of {key}"), "state": states.get(&key).copied().unwrap_or("OPEN"),
                "isDraft": false, "baseRefName": "main", "headRefName": format!("head-{number}"),
                "headRepositoryOwner": {"login": "acme"}, "isCrossRepository": false,
                "mergeQueueEntry": null
            })
        };
        if let Some(head) = body["variables"]["head"].as_str() {
            let nodes: Vec<Value> = match head {
                "web-142" => vec![pr("acme/web-app", 2040)],
                _ => vec![],
            };
            return Some(Reply::json(
                200,
                json!({"data": {"repository": {"pullRequests": {"nodes": nodes}}}}),
            ));
        }
        if let Some(number) = body["variables"]["number"].as_u64() {
            // The PR view's own read, by its number.
            let repo = format!(
                "{}/{}",
                body["variables"]["owner"].as_str().unwrap_or(""),
                body["variables"]["name"].as_str().unwrap_or("")
            );
            return Some(Reply::json(
                200,
                json!({"data": {"repository": {"pullRequest": pr(&repo, number)}}}),
            ));
        }
        // The sidebar's query: each repository's PRs by number.
        let repos = regex::Regex::new(r#"(r\d+): repository\(owner: "([^"]+)", name: "([^"]+)"\)"#)
            .unwrap();
        let numbers = regex::Regex::new(r"(a\d+): pullRequest\(number: (\d+)\)").unwrap();
        let starts: Vec<(usize, String, String)> = repos
            .captures_iter(&text)
            .map(|c| {
                (
                    c.get(0).unwrap().start(),
                    c[1].to_string(),
                    format!("{}/{}", &c[2], &c[3]),
                )
            })
            .collect();
        let mut data = serde_json::Map::new();
        for c in numbers.captures_iter(&text) {
            let at = c.get(0).unwrap().start();
            let Some((_, alias, repo)) = starts.iter().rev().find(|(s, ..)| *s < at) else {
                continue;
            };
            let entry = data.entry(alias.clone()).or_insert_with(|| json!({}));
            entry[&c[1]] = pr(repo, c[2].parse().unwrap());
        }
        Some(Reply::json(200, json!({"data": data})))
    })
}

fn start(github: &Fake) -> TestServer {
    let server = TestServer::start_with_env(&[
        ("GH_TOKEN", "test-token"),
        ("SWITCHBOARD_GITHUB_GRAPHQL", &github.graphql_url()),
        ("SWITCHBOARD_GITHUB_API", &github.url),
    ]);
    common::write_settings(
        &server.home,
        json!({"notifications": false, "linear": false}),
    );
    server
}

/// A clone of acme/web-app on `web-142`.
fn clone(server: &TestServer) -> std::path::PathBuf {
    let dir = server.dir.path().join("web-app");
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["symbolic-ref", "HEAD", "refs/heads/web-142"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "first"]);
    git(
        &dir,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/web-app.git",
        ],
    );
    dir
}

fn tab(server: &TestServer) -> Value {
    server.list()["sessions"][0]["tabs"][0].clone()
}

fn wait_tab(server: &TestServer, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = common::deadline(Duration::from_secs(20));
    loop {
        let t = tab(server);
        if pred(&t) {
            return t;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {t}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn prs(t: &Value) -> Vec<String> {
    t["prs"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Claude Code's PostToolUse for a Bash call, sent as `switchboard hook`
/// sends it, from `pane`.
fn bash_ended(server: &TestServer, pane: &str, command: &str, stdout: &str) {
    let payload = json!({
        "hook_event_name": "PostToolUse", "session_id": "s1", "tool_name": "Bash",
        "tool_use_id": format!("call-{}", stdout.len()),
        "tool_input": {"command": command},
        "tool_response": {"stdout": stdout, "stderr": "", "interrupted": false},
    });
    let msg = ClientMsg::Command {
        args: vec!["hook".into(), "PostToolUse".into()],
        cwd: server.dir.path().to_path_buf(),
        pane: Some(pane.to_string()),
        stdin: Some(payload.to_string().into_bytes()),
        by_hand: false,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = switchboard::mux::socket::run_command_at(&server.socket(), &msg, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
}

#[test]
fn a_tab_follows_every_pr_its_session_opens() {
    let states: States = Arc::default();
    let github = github(states.clone());
    let mut server = start(&github);
    let dir = clone(&server);
    let mut client = server.attach(160, 40);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", dir.display()));
    wait_tab(&server, "the branch's PR", |t| t["pr"] == 2040);
    let pane = tab(&server)["panes"][0]["id"].as_str().unwrap().to_string();

    // The stack's base, then a PR in another repository; one only echoed
    // is no PR the session opened.
    bash_ended(
        &server,
        &pane,
        "gh pr create --base main --head web-140",
        "https://github.com/acme/web-app/pull/2024\n",
    );
    bash_ended(
        &server,
        &pane,
        "cd ~/code/oncall-tools && gh pr create --draft",
        "https://github.com/acme/oncall-tools/pull/318\n",
    );
    bash_ended(
        &server,
        &pane,
        "echo https://github.com/acme/x/pull/9",
        "https://github.com/acme/x/pull/9",
    );
    let t = wait_tab(&server, "both PRs listed", |t| prs(t).len() == 3);
    assert_eq!(
        prs(&t),
        [
            "acme/web-app#2040",
            "acme/web-app#2024",
            "acme/oncall-tools#318"
        ]
    );
    // The branch's PR is current: the label leads with it, and with no
    // ticket, takes its title.
    assert_eq!(t["pr"], 2040);
    assert!(t["label"].as_str().unwrap().starts_with("#2040 "), "{t}");
    wait_tab(&server, "the branch's PR's title", |t| {
        t["label"] == "#2040 Title of acme/web-app#2040"
    });
    client.wait_for("the sidebar's count of the others", |s| {
        s.iter().any(|l| l.contains("#2040") && l.contains("+2"))
    });

    // The picker makes another current, which the PR view open in the tab
    // opens again on, by its number.
    server.ok(&["press", "pr-view"]);
    server.ok(&["press", "tab-prs"]);
    client.wait_text("Show another of this tab's PRs");
    client.type_text("318");
    client.wait_for("the picker filtered to #318", |s| {
        !s.iter().any(|l| l.contains("#2024  web-app"))
    });
    client.type_text("\r");
    let t = wait_tab(&server, "#318 current", |t| t["pr"] == 318);
    assert!(t["label"].as_str().unwrap().starts_with("#318 "), "{t}");
    // Its title, never the branch's PR's, goes with its number, and is
    // the name the tab's banners and notices use.
    wait_tab(&server, "#318's title", |t| {
        t["label"] == "#318 Title of acme/oncall-tools#318"
            && t["name"] == "Title of acme/oncall-tools#318"
    });
    let deadline = common::deadline(Duration::from_secs(20));
    while !github.seen().iter().any(|r| {
        r.json()["variables"]["number"] == 318 && r.json()["variables"]["name"] == "oncall-tools"
    }) {
        assert!(Instant::now() < deadline, "M-v never read #318");
        std::thread::sleep(Duration::from_millis(100));
    }
    server.ok(&["press", "pr-view"]);

    // Merged, it is marked on one answer while the tab is in front, and
    // gone from the list on the next.
    states
        .lock()
        .unwrap()
        .insert("acme/web-app#2024".into(), "MERGED");
    let deadline = common::deadline(Duration::from_secs(30));
    while prs(&tab(&server)).len() == 3 {
        assert!(
            Instant::now() < deadline,
            "the merged PR stayed: {}",
            tab(&server)
        );
        server.ok(&["sources", "refresh"]);
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(
        prs(&tab(&server)),
        ["acme/web-app#2040", "acme/oncall-tools#318"]
    );

    // The list and the pick survive a restart of the layout.
    drop(client);
    server.ok(&["save"]);
    server.restart();
    let t = wait_tab(&server, "the list restored", |t| {
        prs(t).len() == 2 && t["pr"] == 318
    });
    assert_eq!(prs(&t), ["acme/web-app#2040", "acme/oncall-tools#318"]);
}

#[test]
fn a_tab_whose_made_pr_merged_stays_under_merged_back_on_the_default_branch() {
    let states: States = Arc::default();
    let github = github(states.clone());
    let server = start(&github);
    // The main clone on its default branch, as queue-and-clean leaves the
    // tab once the worktree is removed.
    let dir = clone(&server);
    git(&dir, &["checkout", "-q", "-b", "main"]);
    let mut client = server.attach(160, 40);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", dir.display()));
    wait_tab(&server, "the tab in the clone", |t| t["label"] == "web-app");
    let pane = tab(&server)["panes"][0]["id"].as_str().unwrap().to_string();
    bash_ended(
        &server,
        &pane,
        "gh pr create --head web-150",
        "https://github.com/acme/web-app/pull/2050\n",
    );
    wait_tab(&server, "the made PR current", |t| t["pr"] == 2050);
    states
        .lock()
        .unwrap()
        .insert("acme/web-app#2050".into(), "MERGED");
    let deadline = common::deadline(Duration::from_secs(30));
    while tab(&server)["stage"]["key"] != "merged" {
        assert!(
            Instant::now() < deadline,
            "never under Merged: {}",
            tab(&server)
        );
        server.ok(&["sources", "refresh"]);
        std::thread::sleep(Duration::from_millis(300));
    }
    // Answers enough to have taken a merged PR off the list once the tab
    // was in front, and it stays current, under Merged.
    for _ in 0..5 {
        server.ok(&["sources", "refresh"]);
        std::thread::sleep(Duration::from_millis(300));
    }
    let t = tab(&server);
    assert_eq!(t["pr"], 2050, "{t}");
    assert!(t["label"].as_str().unwrap().starts_with("#2050 "), "{t}");
    assert_eq!(t["stage"]["key"], "merged", "{t}");
    let mut mac = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let asks = mac.run(names::CLOSE_MERGED_TABS, Target::Nothing, &[]);
    let Outcome::Asks { question } = asks else {
        panic!("{asks:?}");
    };
    assert_eq!(
        question.words,
        "Close 1 merged tab and remove their worktrees?"
    );
    assert!(
        question.ends && question.list[0].contains("#2050"),
        "{question:?}"
    );

    // In the app they are those of its own filter, whatever the terminal's.
    let mut native = NativeClient::attach_drawing_views(&server, 200, 40);
    native.send(FromNative::Viewing(Some(Viewing {
        view: "tabs".into(),
        item: None,
        filter: None,
        others: Vec::new(),
        day: None,
    })));
    server.ok(&["sidebar-repo", &server.dir.path().to_string_lossy()]);
    let its_id: u32 = t["id"].as_str().unwrap()[1..].parse().unwrap();
    server.ok(&[
        "set",
        "-t",
        &format!("@{its_id}"),
        "@remind_at",
        "4000000000",
    ]);
    let mut merged_under = |filter: Option<&Path>| {
        let filter = filter.map(|dir| ("main".to_string(), dir.canonicalize().unwrap()));
        native.send(FromNative::Repositories(filter.into_iter().collect()));
        native.settle();
        let asks = mac.run(names::CLOSE_MERGED_TABS, Target::Nothing, &[]);
        let on = Target::Tab { tab: TabId(its_id) };
        let its_reminder = Target::Item {
            view: ViewId("reminders".into()),
            item: ItemId(format!("remind:{its_id}")),
        };
        let in_the_views = matches!(asks, Outcome::Asks { .. });
        for on in [on, its_reminder] {
            let CoreReply::Offers { offers } = mac.ask(Wanted::Offers { on }) else {
                panic!("no offers");
            };
            assert!(!offers.is_empty());
            let in_its_menu = offers.iter().any(|o| o.action == "close-merged");
            assert_eq!(in_its_menu, in_the_views, "{offers:?}");
        }
        in_the_views
    };
    assert!(merged_under(None));
    assert!(!merged_under(Some(server.dir.path())));
    assert!(merged_under(Some(&dir)));

    // Other work on a new branch takes it out of Merged and off the list.
    git(&dir, &["checkout", "-q", "-b", "web-151"]);
    let deadline = common::deadline(Duration::from_secs(30));
    // The sidebar's facts follow at the lookups' next answer.
    let left = |t: &Value| prs(t).is_empty() && t["pr"].is_null() && t["stage"]["key"] != "merged";
    while !left(&tab(&server)) {
        assert!(
            Instant::now() < deadline,
            "still under Merged: {}",
            tab(&server)
        );
        server.ok(&["sources", "refresh"]);
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
fn a_looked_at_pr_the_tab_worked_on_stays_under_merged_back_on_the_default_branch() {
    let states: States = Arc::default();
    let github = github(states.clone());
    let server = start(&github);
    let dir = clone(&server);
    git(&dir, &["checkout", "-q", "-b", "main"]);
    let mut client = server.attach(160, 40);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", dir.display()));
    wait_tab(&server, "the tab in the clone", |t| t["label"] == "web-app");
    let pane = tab(&server)["panes"][0]["id"].as_str().unwrap().to_string();
    // A teammate's PR, then another only looked at.
    bash_ended(
        &server,
        &pane,
        "gh pr view 2060",
        "title:\tA teammate's\nurl:\thttps://github.com/acme/web-app/pull/2060\n",
    );
    bash_ended(
        &server,
        &pane,
        "gh pr view 2061",
        "title:\tAnother\nurl:\thttps://github.com/acme/web-app/pull/2061\n",
    );
    wait_tab(&server, "both PRs listed", |t| prs(t).len() == 2);

    // Seen on the first one's head branch, it counts as the session's own.
    git(&dir, &["checkout", "-q", "-b", "head-2060"]);
    let deadline = common::deadline(Duration::from_secs(30));
    while !server
        .ok(&["show", "-t", &pane, "@tab_prs_worked"])
        .contains("acme/web-app#2060")
    {
        assert!(Instant::now() < deadline, "never counted as worked on");
        server.ok(&["sources", "refresh"]);
        std::thread::sleep(Duration::from_millis(300));
    }

    // Landed, both merged, and the tab back on the default branch.
    git(&dir, &["checkout", "-q", "main"]);
    for pr in ["acme/web-app#2060", "acme/web-app#2061"] {
        states.lock().unwrap().insert(pr.into(), "MERGED");
    }
    let deadline = common::deadline(Duration::from_secs(30));
    while tab(&server)["stage"]["key"] != "merged" || prs(&tab(&server)).len() != 1 {
        assert!(
            Instant::now() < deadline,
            "never under Merged with the other dropped: {}",
            tab(&server)
        );
        server.ok(&["sources", "refresh"]);
        std::thread::sleep(Duration::from_millis(300));
    }
    for _ in 0..5 {
        server.ok(&["sources", "refresh"]);
        std::thread::sleep(Duration::from_millis(300));
    }
    let t = tab(&server);
    assert_eq!(prs(&t), ["acme/web-app#2060"], "{t}");
    assert_eq!(t["pr"], 2060, "{t}");
    assert!(t["label"].as_str().unwrap().starts_with("#2060 "), "{t}");
    assert_eq!(t["stage"]["key"], "merged", "{t}");
}
