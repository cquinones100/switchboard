//! The view keys beside a narrow lone pane: each takes the place of the
//! views there, as M-v does, lazygit and M-i among them, a stack of two
//! views included; a view standing in for a split of yours is left as it
//! is, and lazygit refuses a worktree of someone else's PR before anything
//! closes.

#[cfg(feature = "net")]
mod beside {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use crate::common::http::{Fake, Reply};
    use crate::common::{self, TestClient, TestServer, stand_in};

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

    /// GitHub with issue 12 on acme/widgets and PR 41 on its branch.
    fn github() -> Fake {
        Fake::github("test-token", |request| {
            let path = request.path();
            if path.starts_with("/repos/acme/widgets/issues/12/comments") {
                return Some(Reply::json(200, json!([])));
            }
            if path.starts_with("/repos/acme/widgets/issues/12") {
                return Some(Reply::json(
                    200,
                    json!({ "number": 12, "title": "Make the widget blue", "state": "open",
                        "body": "It is red.", "user": { "login": "sam" },
                        "created_at": "2026-10-01T09:00:00Z", "updated_at": "2026-10-01T09:00:00Z",
                        "assignees": [], "labels": [], "comments": 0 }),
                ));
            }
            if path != "/graphql" {
                return None;
            }
            let pr = json!({
                "number": 41, "url": "https://github.com/acme/widgets/pull/41",
                "title": "Blue widgets", "state": "OPEN", "isDraft": false,
                "baseRefName": "main", "headRefName": "issue/12-make-it-blue",
                "headRepositoryOwner": {"login": "acme"}, "author": {"login": "jo"},
                "commits": {"totalCount": 1}, "changedFiles": 0, "body": "Why.",
                "mergeable": "CONFLICTING", "mergeStateStatus": "DIRTY", "mergeQueueEntry": null
            });
            let answer = if request.text().contains("pullRequests") {
                json!({"data": {"repository": {"pullRequests": {"nodes": [pr]}}}})
            } else {
                json!({"data": {"repository": {"pullRequest": pr}}})
            };
            Some(Reply::json(200, answer))
        })
    }

    fn panes(server: &TestServer) -> Vec<Value> {
        server.list()["sessions"][0]["tabs"][0]["panes"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn wait_panes(server: &TestServer, what: &str, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let deadline = common::deadline(Duration::from_secs(10));
        loop {
            let now = panes(server);
            if done(&now) {
                return now;
            }
            assert!(Instant::now() < deadline, "waiting for {what}: {now:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A server with the stand-ins, a repository on issue 12's branch at
    /// the directory `work` gives under its home or its temporary one, the
    /// first pane in it capped at 80 columns, and its id.
    fn at_work(
        github: &Fake,
        work: impl Fn(&TestServer) -> PathBuf,
    ) -> (TestServer, TestClient, PathBuf, String) {
        let server = TestServer::start_with_env_and_settings(
            &[
                ("GH_TOKEN", "test-token"),
                ("SWITCHBOARD_GITHUB_GRAPHQL", &github.graphql_url()),
                ("SWITCHBOARD_GITHUB_API", &github.url),
            ],
            &json!({"notifications": false, "tips": false, "linear": false,
                "sidebar": false, "photos": false, "lone_pane_width": "80"})
            .to_string(),
        );
        let config = server.home.join(".config/switchboard");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("repos.json"),
            json!({ "acme/widgets": { "tickets": "github" } }).to_string(),
        )
        .unwrap();
        stand_in::lazygit(&server.home.join("bin"));
        let work = work(&server);
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q"]);
        git(
            &work,
            &["symbolic-ref", "HEAD", "refs/heads/issue/12-make-it-blue"],
        );
        git(&work, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git(
            &work,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/widgets.git",
            ],
        );
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let name = work.file_name().unwrap().to_string_lossy().into_owned();
        client.type_text(&format!("cd {}\r", work.display()));
        wait_panes(&server, "the shell to cd and the pane capped", |p| {
            p[0]["cwd"].as_str().is_some_and(|d| d.ends_with(&name)) && p[0]["cols"] == 80
        });
        let first = panes(&server)[0]["id"].as_str().unwrap().to_string();
        (server, client, work, first)
    }

    /// M-v: the PR view beside the pane.
    fn pr_beside(server: &TestServer, client: &mut TestClient) {
        client.send(b"\x1bv");
        client.wait_text("✕ Conflicts with main");
        wait_panes(server, "the PR beside", |p| {
            p.len() == 2 && p[1]["options"]["@pr_view"] == "1"
        });
    }

    #[test]
    fn lazygit_and_the_pr_view_take_each_others_place_beside_a_narrow_lone_pane() {
        let github = github();
        let (server, mut client, _work, first) = at_work(&github, |s| s.dir.path().join("widgets"));
        let settings = |more: Value| {
            let mut all = json!({"notifications": false, "tips": false, "linear": false,
                "photos": false, "lone_pane_width": "80"});
            all.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            common::write_settings(&server.home, all);
        };
        let sidebar = |server: &TestServer| {
            server.list()["sessions"][0]["sidebar"]["columns"]
                .as_u64()
                .unwrap_or(0)
        };

        pr_beside(&server, &mut client);
        server.ok(&["press", "lazygit"]);
        client.wait_text("stand-in lazygit in");
        let shown = wait_panes(&server, "lazygit beside", |p| {
            p.len() == 2 && p[1]["options"]["@in_place"] == "lazygit"
        });
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert!(
            shown[0]["options"].get("@pane_parked").is_none(),
            "{shown:?}"
        );
        assert!(
            !shown.iter().any(|p| p["options"].get("@pr_view").is_some()),
            "the PR view closed: {shown:?}"
        );
        // At the diff's share of the spread.
        let spread = shown[0]["cols"].as_u64().unwrap() + shown[1]["cols"].as_u64().unwrap() + 1;
        assert_eq!(
            shown[1]["cols"].as_u64().unwrap(),
            spread * 3 / 4,
            "{shown:?}"
        );

        // M-v: the PR view in lazygit's place.
        pr_beside(&server, &mut client);
        let shown = panes(&server);
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert!(
            !shown
                .iter()
                .any(|p| p["options"].get("@in_place") == Some(&json!("lazygit"))),
            "lazygit closed: {shown:?}"
        );

        // M-i with the PR view focused: the ticket in its place beside the
        // pane, the pane keeping its place.
        client.send(b"\x1bi");
        client.wait_text("It is red.");
        let shown = wait_panes(&server, "the ticket in the PR view's place", |p| {
            p.len() == 2
                && p[1]["options"].get("@ticket_view").is_some()
                && !p.iter().any(|p| p["options"].get("@pr_view").is_some())
        });
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert_eq!(
            shown[1]["options"]["@parked_pane"],
            first.as_str(),
            "{shown:?}"
        );
        let ticket = shown[1]["id"].as_str().unwrap().to_string();

        // Two views stacked beside the pane, the PR view over the ticket,
        // made with views beside a narrow pane off (the sidebar shown, to
        // know the settings were read).
        settings(json!({"views_beside_narrow_pane": false, "sidebar": true}));
        wait_panes(&server, "the settings read", |_| sidebar(&server) > 0);
        server.ok(&["select-pane", "-t", &ticket]);
        client.send(b"\x1bv");
        wait_panes(&server, "the PR view over the ticket", |p| {
            p.len() == 2
                && p[1]["options"]["@pr_view"] == "1"
                && p[1]["options"]["@parked_pane"] == ticket.as_str()
        });
        settings(json!({"sidebar": false}));
        wait_panes(&server, "the settings read", |_| sidebar(&server) == 0);

        // lazygit replaces both, the ticket not brought back.
        server.ok(&["press", "lazygit"]);
        client.wait_text("stand-in lazygit in");
        let shown = wait_panes(&server, "lazygit in place of both", |p| {
            p.len() == 2 && p[1]["options"]["@in_place"] == "lazygit"
        });
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert_eq!(
            shown[1]["options"]["@parked_pane"],
            first.as_str(),
            "{shown:?}"
        );
        std::thread::sleep(Duration::from_millis(300) * common::patience());
        let all = server.list().to_string();
        assert!(!all.contains("@ticket_view"), "the ticket closed: {all}");
        assert!(!all.contains("@pr_view"), "the PR view closed: {all}");
    }

    #[test]
    fn a_view_standing_in_for_a_split_of_yours_is_left_as_it_is() {
        let github = github();
        let (server, mut client, _work, first) = at_work(&github, |s| s.dir.path().join("widgets"));
        // A shell split beside the pane, and the ticket in its place.
        server.ok(&["split", "-t", &first, "-R", "-d"]);
        let shell = wait_panes(&server, "a split", |p| p.len() == 2)[1]["id"]
            .as_str()
            .unwrap()
            .to_string();
        server.ok(&["select-pane", "-t", &shell]);
        client.send(b"\x1bi");
        client.wait_text("It is red.");
        let ticket = wait_panes(&server, "the ticket in the shell's place", |p| {
            p.len() == 2 && p[1]["options"]["@parked_pane"] == shell.as_str()
        })[1]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // M-v: the ticket isn't closed, which would bring the shell back:
        // the PR view opens in the ticket's place, as before.
        client.send(b"\x1bv");
        let shown = wait_panes(&server, "the PR view in the ticket's place", |p| {
            p.len() == 2 && p[1]["options"]["@pr_view"] == "1"
        });
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert_eq!(
            shown[1]["options"]["@parked_pane"],
            ticket.as_str(),
            "{shown:?}"
        );
    }

    /// lazygit asked for with the PR view beside a pane in `work`: refused,
    /// both panes left and no lazygit started.
    fn refused(work: impl Fn(&TestServer) -> PathBuf, mark: bool) {
        let github = github();
        let (server, mut client, work, first) = at_work(&github, work);
        if mark {
            git(&work, &["config", "extensions.worktreeConfig", "true"]);
            git(
                &work,
                &["config", "--worktree", "switchboard.untrusted", "true"],
            );
        }
        pr_beside(&server, &mut client);
        server.ok(&["press", "lazygit"]);
        client.wait_text("M-d shows its diff.");
        std::thread::sleep(Duration::from_millis(300) * common::patience());
        let shown = panes(&server);
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert_eq!(shown[1]["options"]["@pr_view"], "1", "{shown:?}");
        assert!(
            !client
                .screen()
                .iter()
                .any(|l| l.contains("stand-in lazygit in")),
            "lazygit started"
        );
    }

    #[test]
    fn lazygit_is_refused_beside_a_view_in_the_review_folder_closing_nothing() {
        refused(
            |s| s.home.join(".cache/switchboard/pr-review/acme-widgets/41"),
            false,
        );
    }

    #[test]
    fn lazygit_is_refused_beside_a_view_in_a_worktree_marked_untrusted() {
        refused(|s| s.dir.path().join("widgets"), true);
    }
}
