//! What a new tab opens beside its narrow lone pane: the first it has of its PR, its ticket (in the
//! browser view while M-v and M-i open them there) and its
//! plan or note, the focus left in its pane, a PR found later taking the
//! place of what comes after it, and nothing once you have closed it.

#[cfg(feature = "net")]
pub mod beside {
    use std::path::Path;
    use std::process::Command;
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use crate::common::http::{Fake, Reply};
    use crate::common::{self, TestServer};
    use crate::native::NativeClient;
    use switchboard::mux::PaneId;
    use switchboard::mux::native::wire::FromNative;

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

    /// GitHub with issue 12 on acme/widgets, and PR 41 on its branch when
    /// `pr`.
    pub fn github(pr: bool) -> Fake {
        Fake::github("test-token", move |request| {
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
            let node = json!({
                "number": 41, "url": "https://github.com/acme/widgets/pull/41",
                "title": "Blue widgets", "state": "OPEN", "isDraft": false,
                "baseRefName": "main", "headRefName": "issue/12-make-it-blue",
                "headRepositoryOwner": {"login": "acme"}, "author": {"login": "jo"},
                "commits": {"totalCount": 1}, "changedFiles": 0, "body": "Why. https://docs.test/plan",
                "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "mergeQueueEntry": null
            });
            let nodes = if pr { vec![node.clone()] } else { vec![] };
            let answer = if request.text().contains("pullRequests") {
                json!({"data": {"repository": {"pullRequests": {"nodes": nodes}}}})
            } else {
                json!({"data": {"repository": {"pullRequest": if pr { node } else { Value::Null }}}})
            };
            Some(Reply::json(200, answer))
        })
    }

    /// A server asking `fake` for GitHub, its lone panes capped at 80
    /// columns, with `extra` settings over these.
    pub fn server(fake: &Fake, extra: Value) -> TestServer {
        let mut settings = json!({"notifications": false, "tips": false, "linear": false,
            "sidebar": false, "photos": false, "lone_pane_width": "80"});
        for (k, v) in extra.as_object().unwrap() {
            settings[k] = v.clone();
        }
        let server = TestServer::start_with_env_and_settings(
            &[
                ("GH_TOKEN", "test-token"),
                ("SWITCHBOARD_GITHUB_GRAPHQL", &fake.graphql_url()),
                ("SWITCHBOARD_GITHUB_API", &fake.url),
            ],
            &settings.to_string(),
        );
        let config = server.home.join(".config/switchboard");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("repos.json"),
            json!({ "acme/widgets": { "tickets": "github" } }).to_string(),
        )
        .unwrap();
        server
    }

    /// acme/widgets checked out on issue 12's branch.
    pub fn widgets(server: &TestServer) -> std::path::PathBuf {
        let work = server.dir.path().join("widgets");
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
        work
    }

    /// A plain folder with no repository.
    fn plain(server: &TestServer) -> std::path::PathBuf {
        let dir = server.dir.path().join("plain");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The second tab's panes, the one the test opened.
    pub fn panes(server: &TestServer) -> Vec<Value> {
        server.list()["sessions"][0]["tabs"][1]["panes"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    pub fn wait_until(
        server: &TestServer,
        what: &str,
        done: &dyn Fn(&[Value]) -> bool,
    ) -> Vec<Value> {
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

    /// Nothing has opened beside the tab's pane a while after it opened.
    fn stays_alone(server: &TestServer) {
        let until = Instant::now() + Duration::from_millis(1500) * common::patience();
        while Instant::now() < until {
            let now = panes(server);
            assert_eq!(now.len(), 1, "nothing opened beside it: {now:?}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The tab named by its PR, once its lookup has answered.
    pub fn wait_for_pr(server: &TestServer) {
        let deadline = common::deadline(Duration::from_secs(10));
        loop {
            let label = server.list()["sessions"][0]["tabs"][1]["label"].clone();
            if label.as_str().is_some_and(|l| l.contains("#41")) {
                return;
            }
            assert!(Instant::now() < deadline, "waiting for the PR: {label}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn marked(pane: &Value, mark: &str) -> bool {
        pane["options"][mark] == "1"
    }

    /// Opens a tab in `dir`, in front, and gives its pane's id.
    pub fn new_tab(server: &TestServer, dir: &Path) -> String {
        server.ok(&["new-tab", "-c", &dir.to_string_lossy()]);
        wait_until(server, "the tab", &|p| !p.is_empty())[0]["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    #[test]
    fn a_tab_with_a_pr_and_a_ticket_opens_the_pr_view_beside_its_pane() {
        let fake = github(true);
        let server = server(&fake, json!({}));
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let first = new_tab(&server, &work);

        let shown = wait_until(&server, "the PR beside", &|p| {
            p.len() == 2 && marked(&p[1], "@pr_view")
        });
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert_eq!(
            shown[0]["active"], true,
            "the keys stay in the pane: {shown:?}"
        );
        assert!(
            !shown.iter().any(|p| marked(p, "@ticket_view")),
            "{shown:?}"
        );
    }

    #[test]
    fn a_tab_with_only_a_ticket_opens_the_ticket_view() {
        let fake = github(false);
        let server = server(&fake, json!({}));
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        new_tab(&server, &work);

        let shown = wait_until(&server, "the ticket beside", &|p| {
            p.len() == 2 && marked(&p[1], "@ticket_view")
        });
        client.wait_text("It is red.");
        assert_eq!(shown[0]["active"], true, "{shown:?}");
    }

    #[test]
    fn a_tab_with_a_note_opens_it_and_a_pr_found_later_takes_its_place() {
        let fake = github(true);
        let server = server(&fake, json!({}));
        let work = widgets(&server);
        let notes = server.home.join("Notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(
            notes.join("Blue plan.md"),
            "# Blue plan\n\n- [ ] Paint it\n",
        )
        .unwrap();
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let first = new_tab(&server, &plain(&server));
        server.ok(&["set", "-t", &first, "@tab_note_by_you", "Blue plan.md"]);

        wait_until(&server, "Notes beside", &|p| {
            p.len() == 2 && marked(&p[1], "@notes_pane")
        });
        client.wait_text("Paint it");

        // The pane, which kept the keys, moves to the PR's branch.
        client.wait_text("$");
        client.type_text(&format!("cd {}\r", work.display()));
        let shown = wait_until(&server, "the PR in Notes' place", &|p| {
            p.len() == 2 && marked(&p[1], "@pr_view")
        });
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert_eq!(shown[0]["active"], true, "{shown:?}");
    }

    /// The keys in the app's pane are the app's, which the tab's own active
    /// pane says nothing of.
    #[test]
    fn a_note_gone_into_in_the_app_stays_as_a_pr_is_found() {
        let fake = github(true);
        let server = server(&fake, json!({}));
        let work = widgets(&server);
        let notes = server.home.join("Notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(
            notes.join("Blue plan.md"),
            "# Blue plan\n\n- [ ] Paint it\n",
        )
        .unwrap();
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let first = new_tab(&server, &plain(&server));
        server.ok(&["set", "-t", &first, "@tab_note_by_you", "Blue plan.md"]);
        let shown = wait_until(&server, "Notes beside", &|p| {
            p.len() == 2 && marked(&p[1], "@notes_pane")
        });
        let id = |pane: &Value| pane["id"].as_str().unwrap().parse::<PaneId>().unwrap();
        let (own, note) = (id(&shown[0]), id(&shown[1]));
        let mut native = NativeClient::attach(&server, 240, 36);
        native.wait("both panes", |c| c.has(own) && c.has(note));
        native.go(crate::native::tab_at(&server, 1));
        native.focus(note);
        native.settle();
        native.focus(own);
        native.settle();
        native.type_text(&format!("cd {}\n", work.display()));
        native.settle();
        wait_for_pr(&server);
        native.settle();
        let shown = panes(&server);
        assert!(
            shown.len() == 2 && marked(&shown[1], "@notes_pane"),
            "{shown:?}"
        );
    }

    /// A page held while the app's window is behind opens as it comes back.
    #[test]
    fn a_page_held_with_the_app_behind_opens_as_it_comes_back() {
        let fake = github(false);
        let server = server(
            &fake,
            json!({"browser_view": true, "views_in_browser": true}),
        );
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let mut native = NativeClient::attach(&server, 240, 36);
        server.ok(&["new-tab", "-d", "-c", &work.to_string_lossy()]);
        native.wait("the tab", |c| c.tabs.len() == 2);
        native.go(crate::native::tab_at(&server, 1));
        native.settle();
        stays_alone(&server);
        let own = native.pane.unwrap();
        native.send(FromNative::Focus(true));
        let shown = wait_until(&server, "the ticket's page beside", &|p| {
            p.len() == 2 && marked(&p[1], "@browse_view")
        });
        let page = shown[1]["id"].as_str().unwrap().parse::<PaneId>().unwrap();
        native.wait("it on the app's screen", |c| c.shown() == [own, page]);
        assert_eq!(native.pane, Some(own), "the keys stay");
    }

    /// With the app alone, no room is needed beside a terminal's pane.
    #[test]
    fn a_tabs_ticket_shows_beside_it_in_the_app_whatever_a_terminals_room() {
        let fake = github(false);
        let server = server(&fake, json!({"lone_pane_width": "off"}));
        let work = widgets(&server);
        let mut native = NativeClient::attach(&server, 240, 36);
        native.wait_text("$");
        server.ok(&["new-tab", "-d", "-c", &work.to_string_lossy()]);
        native.wait("the tab", |c| c.tabs.len() == 2);
        native.go(crate::native::tab_at(&server, 1));
        native.wait("its ticket beside", |c| c.shown().len() == 2);
        let panes = wait_until(&server, "the ticket", &|p| p.len() == 2);
        assert!(marked(&panes[1], "@ticket_view"), "{panes:?}");
    }

    /// With a terminal attached, a tab the app opens takes none of the columns
    /// of the pane the terminal shows alone.
    #[test]
    fn a_tab_the_app_opens_is_left_whole_for_a_terminal_attached() {
        let fake = github(false);
        let server = server(&fake, json!({"lone_pane_width": "off"}));
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let mut native = NativeClient::attach(&server, 240, 36);
        native.wait_text("$");
        native.type_text(&format!("{} new-tab -c {}\n", common::BIN, work.display()));
        native.wait("the tab", |c| c.tabs.len() == 2);
        native.settle();
        stays_alone(&server);
    }

    /// A tab the app opens behind has the keys in its own pane, and the app
    /// stays where it is.
    #[test]
    fn a_ticket_beside_a_tab_the_app_opened_behind_takes_no_keys() {
        let fake = github(false);
        let server = server(&fake, json!({"lone_pane_width": "off"}));
        let work = widgets(&server);
        let mut native = NativeClient::attach(&server, 240, 36);
        native.wait_text("$");
        let front = native.tab;
        native.settle();
        native.type_text(&format!(
            "{} new-tab -d -c {}\n",
            common::BIN,
            work.display()
        ));
        native.wait("the tab", |c| c.tabs.len() == 2);
        let shown = wait_until(&server, "its ticket", &|p| {
            p.len() == 2 && marked(&p[1], "@ticket_view")
        });
        native.settle();
        let now = panes(&server);
        assert_eq!(now[0]["active"], true, "{shown:?} {now:?}");
        assert_eq!((native.tab, &native.gone_to[..]), (front, &[][..]));
    }

    /// A view a pane's own command opens, in a tab the app has no keys in, is
    /// only listed.
    #[test]
    fn a_view_a_new_tab_asks_for_itself_stays_off_the_apps_screen() {
        let fake = github(false);
        let server = server(&fake, json!({"lone_pane_width": "off"}));
        let mut native = NativeClient::attach(&server, 240, 36);
        native.wait_text("$");
        let front = native.tab.unwrap();
        server.ok(&["new-tab", "-d", "-c", &plain(&server).to_string_lossy()]);
        native.wait("the tab", |c| c.tabs.len() == 2);
        stays_alone(&server);
        let new = crate::native::tab_at(&server, 1);
        native.go(new);
        native.wait("its pane", |c| c.tab == Some(new) && c.pane.is_some());
        let own = native.pane.unwrap();
        native.go(front);
        native.settle();
        let draft = server.home.join("draft.md");
        std::fs::write(&draft, "# Draft\n").unwrap();
        let (code, out, err) =
            server.typed_in(&own.to_string(), &["view-beside", &draft.to_string_lossy()]);
        assert_eq!(code, 0, "{out}{err}");
        wait_until(&server, "the view", &|p| p.len() == 2);
        native.settle();
        native.go(new);
        native.wait("its panes listed", |c| c.listed().len() == 2);
        native.settle();
        assert_eq!(native.shown(), [own]);
    }

    /// What is open stays with no room left for what would take its place.
    #[test]
    fn a_ticket_stays_beside_in_the_app_when_the_pr_has_no_room() {
        let fake = github(true);
        let server = server(&fake, json!({"lone_pane_width": "off"}));
        let work = widgets(&server);
        let mut native = NativeClient::attach(&server, 100, 30);
        native.wait_text("$");
        server.ok(&["new-tab", "-d", "-c", &work.to_string_lossy()]);
        native.wait("the tab", |c| c.tabs.len() == 2);
        native.go(crate::native::tab_at(&server, 1));
        wait_for_pr(&server);
        stays_alone(&server);
        let own = panes(&server)[0]["id"].as_str().unwrap().to_string();
        let view = server.ok(&["split", "-d", "-t", &own]);
        let view = view.trim();
        let tab = native.tab.unwrap().to_string();
        server.ok(&["set", "-t", view, "@ticket_view", "1"]);
        server.ok(&["set", "-t", &tab, "@tab_beside", &format!("ticket {view}")]);
        server.ok(&["set", "-t", &tab, "@tab_name", "Blue"]);
        std::thread::sleep(Duration::from_millis(1500) * common::patience());
        let panes = panes(&server);
        assert!(panes.len() == 2 && panes[1]["id"] == view, "{panes:?}");
    }

    #[test]
    fn a_tab_with_nothing_of_its_own_opens_nothing() {
        let fake = github(false);
        let server = server(&fake, json!({}));
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        new_tab(&server, &plain(&server));
        stays_alone(&server);
    }

    #[test]
    fn a_view_closed_by_hand_isnt_opened_again() {
        let fake = github(false);
        let server = server(&fake, json!({}));
        let work = widgets(&server);
        let notes = server.home.join("Notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(notes.join("Blue plan.md"), "# Blue plan\n").unwrap();
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let first = new_tab(&server, &work);
        wait_until(&server, "the ticket beside", &|p| {
            p.len() == 2 && marked(&p[1], "@ticket_view")
        });
        client.wait_text("It is red.");

        // M-i closes it; a note set since opens nothing.
        client.send(b"\x1bi");
        wait_until(&server, "the ticket closed", &|p| p.len() == 1);
        server.ok(&["set", "-t", &first, "@tab_note_by_you", "Blue plan.md"]);
        stays_alone(&server);
    }

    #[test]
    fn nothing_opens_with_no_room() {
        let fake = github(true);
        let server = self::server(&fake, json!({"lone_pane_width": "off"}));
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        new_tab(&server, &work);
        wait_for_pr(&server);
        stays_alone(&server);
    }

    #[test]
    fn a_tab_opened_behind_stays_behind_as_its_view_opens() {
        let fake = github(true);
        let server = server(&fake, json!({}));
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        server.ok(&["new-tab", "-d", "-c", &work.to_string_lossy()]);

        let shown = wait_until(&server, "the PR beside", &|p| {
            p.len() == 2 && marked(&p[1], "@pr_view")
        });
        assert_eq!(shown[0]["active"], true, "{shown:?}");
        let tabs = server.list()["sessions"][0]["tabs"].clone();
        assert_eq!(
            tabs[0]["current"], true,
            "the first tab stays in front: {tabs}"
        );
        assert_eq!(tabs[1]["current"], false, "{tabs}");
    }

    /// The tab's option `name`.
    fn tab_opt(server: &TestServer, name: &str) -> Value {
        server.list()["sessions"][0]["tabs"][1]["options"][name].clone()
    }

    #[test]
    fn with_the_views_in_the_browser_a_ticket_and_then_a_pr_open_there() {
        let fake = github(false);
        let server = server(
            &fake,
            json!({"browser_view": true, "views_in_browser": true}),
        );
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let first = new_tab(&server, &work);

        let shown = wait_until(&server, "the ticket's page beside", &|p| {
            p.len() == 2 && marked(&p[1], "@browse_view")
        });
        assert_eq!(shown[0]["id"], first.as_str(), "{shown:?}");
        assert_eq!(
            shown[0]["active"], true,
            "the keys stay in the pane: {shown:?}"
        );
        assert_eq!(
            tab_opt(&server, "@tab_browse"),
            "https://github.com/acme/widgets/issues/12"
        );
        let page = shown[1]["id"].clone();

        // The PR its Claude opened takes the ticket page's place.
        server.ok(&["set", "-t", &first, "@tab_prs_made", "acme/widgets#41"]);
        server.ok(&["set", "-t", &first, "@tab_prs", "acme/widgets#41"]);
        let deadline = common::deadline(Duration::from_secs(10));
        while tab_opt(&server, "@tab_browse") != "https://github.com/acme/widgets/pull/41" {
            assert!(
                Instant::now() < deadline,
                "waiting for the PR's page: {:?}",
                panes(&server)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let shown = wait_until(&server, "the PR's page beside", &|p| {
            p.len() == 2 && marked(&p[1], "@browse_view") && p[1]["id"] != page
        });
        assert_eq!(shown[0]["active"], true, "{shown:?}");
        assert!(
            !shown
                .iter()
                .any(|p| marked(p, "@pr_view") || marked(p, "@ticket_view")),
            "{shown:?}"
        );
    }

    #[test]
    fn a_page_opens_in_a_terminal_behind_another_window() {
        let fake = github(false);
        let server = server(
            &fake,
            json!({"browser_view": true, "views_in_browser": true}),
        );
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        client.send(b"\x1b[O");
        new_tab(&server, &work);
        wait_until(&server, "the ticket's page beside", &|p| {
            p.len() == 2 && marked(&p[1], "@browse_view")
        });
    }

    #[test]
    fn a_tab_opened_behind_opens_its_page_once_it_is_shown() {
        let fake = github(false);
        let server = server(
            &fake,
            json!({"browser_view": true, "views_in_browser": true}),
        );
        let work = widgets(&server);
        let mut client = server.attach(240, 36);
        client.wait_text("$");
        server.ok(&["new-tab", "-d", "-c", &work.to_string_lossy()]);
        wait_until(&server, "the tab", &|p| !p.is_empty());
        stays_alone(&server);

        let tab = server.list()["sessions"][0]["tabs"][1]["id"]
            .as_str()
            .unwrap()
            .to_string();
        server.ok(&["select-tab", "-t", &tab]);
        let shown = wait_until(&server, "the ticket's page beside", &|p| {
            p.len() == 2 && marked(&p[1], "@browse_view")
        });
        assert_eq!(shown[0]["active"], true, "{shown:?}");
    }

    #[test]
    fn a_tab_opened_with_nobody_looking_opens_its_page_as_a_terminal_attaches() {
        let fake = github(false);
        let server = server(
            &fake,
            json!({"browser_view": true, "views_in_browser": true}),
        );
        let work = widgets(&server);
        let mut first = server.attach(240, 36);
        first.wait_text("$");
        drop(first);
        let deadline = common::deadline(Duration::from_secs(10));
        while server.list()["clients"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
        {
            assert!(Instant::now() < deadline, "waiting for the terminal to go");
            std::thread::sleep(Duration::from_millis(50));
        }
        server.ok(&["new-tab", "-c", &work.to_string_lossy()]);
        wait_until(&server, "the tab", &|p| !p.is_empty());
        stays_alone(&server);

        let mut client = server.attach(240, 36);
        client.wait_text("$");
        let shown = wait_until(&server, "the ticket's page beside", &|p| {
            p.len() == 2 && marked(&p[1], "@browse_view")
        });
        assert_eq!(shown[0]["active"], true, "{shown:?}");
    }
}
