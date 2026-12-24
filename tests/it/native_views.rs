//! The macOS app's own view of a tab's PR (src/mux/native/views.rs), beside
//! a terminal on the same server: M-v opens and closes it in the app and the
//! pane view in the terminal, it goes where the pane view would, the keys
//! and the palette are its while it has them, and it is still open after an
//! upgrade. GitHub is a stand-in on 127.0.0.1.

#![cfg(feature = "net")]

use std::time::{Duration, Instant};

use serde_json::json;

use crate::agent::{hook, session_file};
use crate::common;

use crate::common::frontend::TestFrontend;
use crate::common::stand_in::{self, OPENERS};
use crate::common::{TempDir, TestServer, http::Fake};
use crate::native::{NativeClient, key};
use crate::tab_beside::beside::{
    github, marked, new_tab, server, wait_for_pr, wait_until, widgets,
};
use switchboard::mux::TabId;
use switchboard::mux::native::wire::{FromNative, ViewSaid, Viewed};
use switchboard::views::image::cache::Cache;
use switchboard_protocol::PrId;
use switchboard_protocol::frontend::{Frontend, Wanted};
use switchboard_protocol::server::Reply;

const PR: &str = "acme/widgets#41";

/// A server with the PR's tab in front of an app of its own, its lone pane
/// at most `width` wide, and that pane.
fn on_the_pr(fake: &Fake, width: &str) -> (TestServer, NativeClient, String) {
    let server = server(
        fake,
        json!({ "lone_pane_width": width, "behavior_map": true }),
    );
    let work = widgets(&server);
    let mut app = NativeClient::attach(&server, 240, 36);
    app.wait_text("$");
    let pane = new_tab(&server, &work);
    wait_for_pr(&server);
    app.wait("the tab", |c| {
        c.screen.panes.iter().any(|p| p.pane.to_string() == pane)
    });
    (server, app, pane)
}

fn is_open(app: &NativeClient) -> bool {
    matches!(app.views.last(), Some(Some(Viewed::Pr { pr, own: true, several: false })) if pr == PR)
        && app.screen.view.is_some()
}

fn is_closed(app: &NativeClient) -> bool {
    matches!(app.views.last(), Some(None)) && app.screen.view.is_none()
}

fn has_keys(app: &NativeClient) -> bool {
    app.screen.view.as_ref().is_some_and(|v| v.focused)
}

fn tab_of(app: &NativeClient) -> TabId {
    app.screen.tab.unwrap()
}

#[test]
fn m_v_opens_the_apps_own_view_and_the_pane_view_in_a_terminal() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake, "off");
    app.send(key("M-v"));
    app.wait("its view", is_open);
    let (view, under) = (
        app.screen.view.clone().unwrap(),
        app.screen.panes[0].clone(),
    );
    assert_eq!(
        (view.x, view.y, view.cols, view.rows),
        (under.x, under.y, under.cols, under.rows),
        "in the pane's place"
    );
    assert!(view.focused);
    // Nothing typed or pasted reaches the pane under it.
    app.type_text("x");
    app.send(FromNative::Paste("pasted".into()));
    app.settle();
    let under = server.ok(&["capture-pane", "-t", &pane]);
    assert!(!under.contains('x') && !under.contains("pasted"), "{under}");

    // Its menu is the palette's, and what is its own to do is sent it.
    let tab = tab_of(&app);
    let offers = ["read-again", "failing-checks"].map(String::from).to_vec();
    app.send(FromNative::View {
        tab,
        said: ViewSaid::Offers(offers),
    });
    let lists = |c: &NativeClient, name: &str| c.commands.iter().any(|c| c.name == name);
    app.wait("its commands", |c| lists(c, "pr-view-read-again"));
    assert!(lists(&app, "pr-view-failing-checks") && !lists(&app, "pr-view-resolve-conflicts"));
    app.send(FromNative::Run("pr-view-read-again".into()));
    app.wait("the command", |c| c.view_runs == ["read-again"]);
    // With no Claude to type it into, the view stays.
    let views = app.views.len();
    server.ok(&["press", "resolve-conflicts"]);
    app.settle();
    assert!(is_open(&app) && app.views.len() == views);
    app.send(key("Escape"));
    app.settle();

    app.send(key("M-v"));
    app.wait("it closed", is_closed);
    app.wait("its commands gone", |c| !lists(c, "pr-view-read-again"));
    app.send(key("M-v"));
    app.wait("its view again", is_open);
    // "End the pane" is the view's too, the pane under it left alone.
    app.send(FromNative::Run("close-pane".into()));
    app.wait("it closed for the command", is_closed);
    app.send(key("M-v"));
    app.wait("its view back", is_open);
    assert_eq!(app.screen.panes[0].pane.to_string(), pane);
    app.send(key("M-c"));
    app.wait("it closed by M-c", is_closed);
    // Closed by a key of its own, the next M-v opens it.
    app.send(key("M-v"));
    app.wait("its view again", is_open);
    app.send(FromNative::View {
        tab,
        said: ViewSaid::Closed,
    });
    app.wait("its place gone", |c| c.screen.view.is_none());
    app.type_text("echo typ''ed\n");
    app.wait_text("typed");
    let one = wait_until(&server, "the panes", &|p| p.len() == 1);
    assert!(!marked(&one[0], "@pr_view"));

    // The terminal's opens the pane view, over the app's own.
    app.send(key("M-v"));
    app.wait("its view again", is_open);
    let mut terminal = server.attach(200, 36);
    terminal.wait_text("$");
    terminal.type_text("\x1bv");
    wait_until(&server, "the pane view", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
    app.wait("the app's own closed", is_closed);
    // M-v in the app closes the pane view already open there.
    app.send(key("M-v"));
    wait_until(&server, "it closed", &|p| {
        !p.iter().any(|p| marked(p, "@pr_view"))
    });
    app.settle();
    assert!(is_closed(&app));
}

#[test]
fn beside_a_narrow_pane_the_apps_view_takes_the_side_panel_and_the_keys_move_to_and_from_it() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake, "80");
    // The one the tab opened beside its pane by itself is a pane.
    wait_until(&server, "the PR beside", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
    app.send(key("M-v"));
    wait_until(&server, "it closed", &|p| p.len() == 1);
    app.send(key("M-v"));
    app.wait("its view", |c| is_open(c) && has_keys(c));
    let (view, beside) = (
        app.screen.view.clone().unwrap(),
        app.screen.panes[0].clone(),
    );
    assert!(
        view.x >= beside.x + beside.cols && view.cols > 80,
        "{view:?} {beside:?}"
    );
    app.send(key("C-w"));
    app.send(key("h"));
    app.wait("the pane's keys", |c| !has_keys(c));
    app.type_text("echo in''-pane\n");
    app.wait_text("in-pane");
    // A command that gives the pane the keys takes them from the view.
    app.send(key("C-w"));
    app.send(key("l"));
    app.wait("the view's keys", has_keys);
    server.ok(&["select-pane", "-t", &pane]);
    app.wait("the pane's keys", |c| !has_keys(c));
    // In a window with no room for both it covers the pane, so it has them.
    app.resize(100, 36);
    app.wait("the view over the pane", |c| {
        has_keys(c) && c.screen.view.as_ref().is_some_and(|v| v.x < 80)
    });
    app.resize(240, 36);
    app.wait("the view beside", |c| {
        c.screen.view.as_ref().is_some_and(|v| v.x > 80)
    });
    app.send(key("C-w"));
    app.send(key("h"));
    app.wait("the pane's keys", |c| !has_keys(c));
    app.send(key("C-w"));
    app.send(key("l"));
    app.wait("the view's keys", has_keys);
    // The diff, opened, takes the panel.
    server.ok(&["split", "-t", &pane]);
    app.wait("it closed", is_closed);
}

#[test]
fn a_tab_with_no_pr_opens_the_pane_view_in_the_app_too() {
    let fake = github(false);
    let server = server(&fake, json!({ "lone_pane_width": "off" }));
    let work = widgets(&server);
    let mut app = NativeClient::attach(&server, 200, 36);
    app.wait_text("$");
    new_tab(&server, &work);
    app.settle();
    app.send(key("M-v"));
    wait_until(&server, "the branch's CI", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
    app.settle();
    assert_eq!(app.views, []);
    // The ticket's, the app's own, goes over it, and M-v has it back.
    app.send(key("M-i"));
    app.wait("the ticket", |c| c.screen.view.is_some());
    app.send(key("M-v"));
    app.wait("it closed", is_closed);
    wait_until(&server, "the branch's CI", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
}

#[test]
fn the_ticket_opens_in_the_apps_own_view_in_the_prs_place() {
    let fake = github(true);
    let (_server, mut app, _) = on_the_pr(&fake, "off");
    app.send(key("M-v"));
    app.wait("the PR", is_open);
    app.send(key("M-i"));
    app.wait(
        "the ticket",
        |c| matches!(c.views.last(), Some(Some(Viewed::Ticket(id))) if id.contains("12")),
    );
    app.send(key("M-i"));
    app.wait("it closed", is_closed);
}

#[test]
fn a_view_of_the_apps_is_still_open_after_an_upgrade() {
    let fake = github(true);
    let (server, mut app, _) = on_the_pr(&fake, "off");
    app.send(key("M-v"));
    app.wait("its view", is_open);
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    app.wait("the new build's word", |c| c.hellos.len() == 2);
    app.wait("its view", |c| has_keys(c) && is_open(c));
    app.send(key("M-v"));
    app.wait("it closed", is_closed);
}

#[test]
fn letting_the_tabs_ticket_go_closes_the_apps_view_of_it() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake, "off");
    server.ok(&["set", "-t", &pane, "@tab_ticket", "acme/widgets#13"]);
    app.send(key("M-i"));
    app.wait(
        "the ticket chosen",
        |c| matches!(c.views.last(), Some(Some(Viewed::Ticket(id))) if id == "acme/widgets#13"),
    );
    app.send(FromNative::Run("choose-ticket".into()));
    app.wait("the list", |c| {
        format!("{:?}", c.boxes).contains("Automatic")
    });
    app.send(key("Enter"));
    app.wait("it closed", is_closed);
}

#[test]
fn a_view_follows_the_branch_its_tab_checks_out() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake, "off");
    app.send(key("M-v"));
    app.wait("the PR", is_open);
    server.ok(&["send-keys", "-t", &pane, "git switch -c other", "Enter"]);
    // With no PR of its own, the last stays, with nothing offered on what is
    // checked out.
    app.wait(
        "the other branch",
        |c| matches!(c.views.last(), Some(Some(Viewed::Pr { pr, own: false, .. })) if pr == PR),
    );
    assert!(app.screen.view.is_some());
    // No tab is on it, so only the view hears that a read of it answered.
    let told = app.views.len();
    let mut core = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let wanted = Wanted::Pr {
        pr: PrId(PR.into()),
    };
    let Reply::Pr { pr } = core.ask(wanted) else {
        panic!("no PR");
    };
    assert!(pr.pr.read.reading);
    app.wait("the read's answer", |c| c.views.len() > told);
}

#[test]
fn a_view_is_sent_the_pictures_it_asks_for_by_their_link() {
    let fake = github(true);
    let (server, mut app, _) = on_the_pr(&fake, "off");
    let link = "https://pictures.test/a.png";
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 2, image::Rgba([9, 8, 7, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let cache = Cache::at(server.home.join(".cache/switchboard"));
    cache.keep_asset(link, "png", png.get_ref()).unwrap();
    app.send(key("M-v"));
    app.wait("its view", is_open);
    let tab = tab_of(&app);
    app.send(FromNative::View {
        tab,
        said: ViewSaid::Pictures {
            diagrams: vec![],
            links: vec!["file:///etc/hosts".into(), link.into()],
        },
    });
    app.wait("the picture", |c| {
        c.view_pictures.first().is_some_and(|(of, key)| {
            of == link && c.pictures.iter().any(|p| (p.0, p.1, p.2) == (*key, 4, 2))
        })
    });
    assert_eq!(app.view_pictures.len(), 1);

    // An issue's words may be anyone's, so a link in them is never followed.
    app.send(key("M-i"));
    app.wait("the issue", |c| {
        matches!(c.views.last(), Some(Some(Viewed::Ticket(_))))
    });
    let asked = |diagrams: Vec<String>, links: Vec<String>| FromNative::View {
        tab,
        said: ViewSaid::Pictures { diagrams, links },
    };
    app.send(asked(vec![], vec![link.into()]));
    // The PR's, asked for after it, comes with none before it.
    app.send(key("M-v"));
    app.wait("the PR", is_open);
    let other = "https://pictures.test/b.png";
    cache.keep_asset(other, "png", png.get_ref()).unwrap();
    app.send(asked(vec![], vec![other.into()]));
    app.wait("the other picture", |c| {
        c.view_pictures.last().is_some_and(|(of, _)| of == other)
    });
    assert_eq!(app.view_pictures.len(), 2);
}

#[test]
fn m_l_opens_the_ticket_the_apps_view_shows_whatever_is_checked_out() {
    let fake = github(true);
    let dir = TempDir::new("m-l");
    let opened = dir.0.join("opened");
    let (server, mut app, pane) = on_the_pr(&fake, "off");
    let tools = server.home.join("bin");
    std::fs::create_dir_all(&tools).unwrap();
    stand_in::desktop(&tools, OPENERS, &opened, &dir.0.join("clipboard"));
    app.send(key("M-i"));
    app.wait("the ticket", |c| {
        matches!(c.views.last(), Some(Some(Viewed::Ticket(_))))
    });
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "git switch -c issue/13-other",
        "Enter",
    ]);
    let head = server.dir.path().join("widgets/.git/HEAD");
    app.wait("the other branch", |_| {
        std::fs::read_to_string(&head).is_ok_and(|h| h.contains("issue/13-other"))
    });
    app.send(key("M-l"));
    let said = || std::fs::read_to_string(&opened).unwrap_or_default();
    app.wait("its link opened", |_| said().contains("/issues/"));
    assert!(said().contains("/issues/12"), "{}", said());
}

#[test]
fn m_u_lists_the_links_of_the_pr_in_the_apps_view_not_of_the_pane_under_it() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake, "off");
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "echo https://under.test/a",
        "Enter",
    ]);
    app.wait_text("https://under.test/a");
    app.send(key("M-v"));
    app.wait("its view", is_open);
    // As the app asks for what its view shows, until it has been read.
    let mut core = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let until = common::deadline(Duration::from_secs(10));
    loop {
        let wanted = Wanted::Pr {
            pr: PrId(PR.into()),
        };
        if matches!(core.ask(wanted), Reply::Pr { pr } if pr.about.is_some()) {
            break;
        }
        assert!(Instant::now() < until, "the PR was never read whole");
        std::thread::sleep(Duration::from_millis(50));
    }
    app.send(key("M-u"));
    app.wait("the link", |c| {
        format!("{:?}", c.boxes).contains("https://docs.test/plan")
    });
    assert!(!format!("{:?}", app.boxes).contains("under.test"));
}

#[test]
fn m_d_brings_back_the_diff_under_the_apps_view() {
    let fake = github(true);
    let (server, mut app, _) = on_the_pr(&fake, "off");
    let diff = |p: &[serde_json::Value]| {
        let its = p.iter().find(|p| p["options"]["@in_place"] == "diff")?;
        its["id"].as_str().map(str::to_string)
    };
    app.send(key("M-d"));
    let panes = wait_until(&server, "the diff", &|p| diff(p).is_some());
    app.send(key("M-v"));
    app.wait("the PR over it", is_open);
    app.send(key("M-d"));
    app.wait("it closed", is_closed);
    // The sidebar's own key for it shows it too.
    app.send(key("M-v"));
    app.wait("the PR over it again", is_open);
    server.ok(&["press", "toggle-sidebar"]);
    server.ok(&["press", "focus-sidebar"]);
    app.wait("the sidebar's keys", |c| !has_keys(c));
    app.send(key("d"));
    app.wait("it closed again", is_closed);
    let after = wait_until(&server, "the diff", &|p| diff(p).is_some());
    assert_eq!(diff(&after), diff(&panes));
}

#[test]
fn the_next_tab_that_needs_you_shows_the_claude_under_the_apps_view() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake, "off");
    let panes = wait_until(&server, "its pane", &|p| p.iter().any(|p| p["id"] == *pane));
    let pid = panes.iter().find(|p| p["id"] == *pane).unwrap()["pid"]
        .as_u64()
        .unwrap();
    session_file(&server.home, pid, json!({ "sessionId": "s" }));
    let tab = tab_of(&app);
    app.send(key("M-v"));
    app.wait("the PR over Claude", is_open);
    server.ok(&["new-tab", "-n", "other"]);
    app.wait("another tab", |c| c.screen.tab != Some(tab));
    let asks = json!({ "tool_name": "Bash", "tool_input": { "command": "git push" } });
    hook(&server, &pane, "PermissionRequest", asks);
    app.send(key("M-a"));
    app.wait("the waiting tab", |c| c.screen.tab == Some(tab));
    app.wait("its Claude shown", is_closed);
}

#[test]
fn the_behavior_map_asked_for_again_comes_out_from_under_the_apps_view() {
    let fake = github(true);
    let (server, mut app, _) = on_the_pr(&fake, "off");
    server.ok(&["press", "behavior-map"]);
    wait_until(&server, "the map", &|p| {
        p.iter().any(|p| marked(p, "@behavior_map"))
    });
    app.send(key("M-v"));
    app.wait("the PR over it", is_open);
    server.ok(&["press", "behavior-map"]);
    app.wait("it closed", is_closed);
    wait_until(&server, "the map", &|p| {
        p.iter().any(|p| marked(p, "@behavior_map"))
    });
}

#[test]
fn a_view_beside_a_pane_a_narrowed_window_puts_it_over_is_closed_for_the_pane() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake, "80");
    wait_until(&server, "the PR beside", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
    app.send(key("M-v"));
    wait_until(&server, "it closed", &|p| p.len() == 1);
    app.resize(100, 36);
    app.wait("the narrow window", |c| c.screen.cols == 100);
    server.ok(&["press", "behavior-map"]);
    wait_until(&server, "the map in its place", &|p| {
        p.iter()
            .any(|p| marked(p, "@behavior_map") && p["id"] != pane.as_str())
    });
    app.resize(240, 36);
    app.wait("the wide window", |c| c.screen.cols == 240);
    app.send(key("M-v"));
    app.wait("the PR beside it", |c| {
        c.screen.view.as_ref().is_some_and(|v| v.x > 80)
    });
    app.resize(100, 36);
    app.wait("the PR over it", |c| {
        c.screen.view.as_ref().is_some_and(|v| v.x < 80)
    });
    server.ok(&["press", "behavior-map"]);
    app.wait("the map again", is_closed);
}

/// The app's view of the PR beside a pane at most 80 wide.
fn beside_the_pane(fake: &Fake) -> (TestServer, NativeClient, String) {
    let (server, mut app, pane) = on_the_pr(fake, "80");
    wait_until(&server, "the PR beside", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
    app.send(key("M-v"));
    wait_until(&server, "it closed", &|p| p.len() == 1);
    app.send(key("M-v"));
    app.wait("its view", |c| {
        is_open(c) && c.screen.view.as_ref().is_some_and(|v| v.x > 80)
    });
    (server, app, pane)
}

#[test]
fn what_claude_shows_beside_the_pane_leaves_the_apps_view_there() {
    let fake = github(true);
    let (server, mut app, pane) = beside_the_pane(&fake);
    let file = server.home.join("draft.md");
    std::fs::write(&file, "# A draft\n").unwrap();
    let file = file.to_string_lossy();
    let (code, _, why) = server.typed_in(&pane, &["view-beside", &file]);
    assert!(code != 0 && why.contains("No empty room"), "{code} {why}");
    app.settle();
    assert!(is_open(&app));
}

#[test]
fn the_failing_checks_take_the_apps_views_place_beside_the_pane() {
    let fake = github(true);
    let (server, mut app, pane) = beside_the_pane(&fake);
    server.ok(&["press", "failing-checks"]);
    app.wait("the checks in its place", is_closed);
    let panes = wait_until(&server, "the checks", &|p| p.len() == 2);
    let its = panes.iter().find(|p| p["id"] == pane.as_str()).unwrap();
    assert_eq!(its["cols"], 80, "{panes:?}");
}

#[test]
fn notes_take_the_apps_views_place_beside_the_pane() {
    let fake = github(true);
    let (server, mut app, pane) = beside_the_pane(&fake);
    app.send(key("M-e"));
    app.wait("the note in its place", is_closed);
    let panes = wait_until(&server, "the note", &|p| p.len() == 2);
    let its = panes.iter().find(|p| p["id"] == pane.as_str()).unwrap();
    assert_eq!(its["cols"], 80, "{panes:?}");
}
