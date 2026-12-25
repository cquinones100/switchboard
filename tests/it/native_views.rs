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
use crate::native::NativeClient;
use crate::tab_beside::beside::{
    github, marked, new_tab, panes, server, wait_for_pr, wait_until, widgets,
};
use switchboard::mux::TabId;
use switchboard::mux::native::wire::{FromNative, ViewSaid, Viewed, What};
use switchboard::views::image::cache::Cache;
use switchboard_protocol::PrId;
use switchboard_protocol::frontend::{Frontend, Wanted};
use switchboard_protocol::server::Reply;

const PR: &str = "acme/widgets#41";

/// A server with the PR's tab in front of an app of its own, and that tab's
/// pane.
fn on_the_pr(fake: &Fake) -> (TestServer, NativeClient, String) {
    let server = server(
        fake,
        json!({ "lone_pane_width": "off", "behavior_map": true }),
    );
    let work = widgets(&server);
    let mut app = NativeClient::attach(&server, 240, 36);
    app.wait_text("$");
    let pane = new_tab(&server, &work);
    wait_for_pr(&server);
    opened_beside_closed(&server, &mut app, "@pr_view", "M-v");
    (server, app, pane)
}

/// Closes the pane view a tab opens beside its pane by itself.
fn opened_beside_closed(server: &TestServer, app: &mut NativeClient, mark: &str, key: &str) {
    wait_until(server, "it beside", &|p| p.iter().any(|p| marked(p, mark)));
    app.wait("both", |c| {
        c.tab.is_some_and(|t| t.0 == 2) && c.shown().len() == 2
    });
    app.settle();
    app.key(key);
    wait_until(server, "it closed", &|p| p.len() == 1);
    app.wait("the pane alone", |c| c.shown().len() == 1);
    app.settle();
}

fn is_open(app: &NativeClient) -> bool {
    matches!(app.views.last(), Some(Some(Viewed::Pr { pr, own: true, several: false })) if pr == PR)
        && app.view().is_some()
}

/// Its view opened with this key, in a window with no room for it beside
/// its pane.
fn opened_over(app: &mut NativeClient, key: &str) {
    app.key(key);
    app.wait("its view", |c| c.view().is_some_and(|v| v.keys));
    app.stand(true, true);
}

fn is_closed(app: &NativeClient) -> bool {
    matches!(app.views.last(), Some(None)) && app.view().is_none()
}

fn has_keys(app: &NativeClient) -> bool {
    app.view_has_keys()
}

fn tab_of(app: &NativeClient) -> TabId {
    app.tab.unwrap()
}

#[test]
fn m_v_opens_the_apps_own_view_and_the_pane_view_in_a_terminal() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake);
    app.key("M-v");
    app.wait("its view", is_open);
    let view = app.view().unwrap();
    assert!(
        !view.covers,
        "beside the pane, whatever a terminal's is held to"
    );
    assert_eq!(view.over.to_string(), pane);
    app.stand(true, true);
    assert!(has_keys(&app));
    // Nothing typed or pasted reaches the pane under it.
    app.type_text("x");
    app.send(FromNative::Paste {
        on: app.on(),
        text: "pasted".into(),
    });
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
    app.run("pr-view-read-again");
    app.wait("the command", |c| c.view_runs == ["read-again"]);
    // With no Claude to type it into, the view stays.
    let views = app.views.len();
    server.ok(&["press", "resolve-conflicts"]);
    app.settle();
    assert!(is_open(&app) && app.views.len() == views);
    app.key("Escape");
    app.settle();

    app.key("M-v");
    app.wait("it closed", is_closed);
    app.wait("its commands gone", |c| !lists(c, "pr-view-read-again"));
    app.key("M-v");
    app.wait("its view again", is_open);
    // "End the pane" is the view's too, the pane under it left alone.
    app.run("close-pane");
    app.wait("it closed for the command", is_closed);
    app.key("M-v");
    app.wait("its view back", is_open);
    assert_eq!(app.shown()[0].to_string(), pane);
    app.key("M-c");
    app.wait("it closed by M-c", is_closed);
    // Closed by a key of its own, the next M-v opens it.
    app.key("M-v");
    app.wait("its view again", is_open);
    app.close_view();
    app.type_text("echo typ''ed\n");
    app.wait_text("typed");
    let one = wait_until(&server, "the panes", &|p| p.len() == 1);
    assert!(!marked(&one[0], "@pr_view"));

    // The terminal's opens the pane view, leaving the app's own there.
    app.key("M-v");
    app.wait("its view again", is_open);
    let mut terminal = server.attach(200, 36);
    terminal.wait_text("$");
    terminal.type_text("\x1b2");
    app.settle();
    terminal.type_text("\x1bv");
    let is_marked = |p: &[serde_json::Value]| p.iter().any(|p| marked(p, "@pr_view"));
    wait_until(&server, "the pane view", &|p| is_marked(p));
    app.settle();
    assert!(is_open(&app));
    // M-v in the app closes its own, and opens it again, not that one.
    app.key("M-v");
    app.wait("it closed", is_closed);
    app.key("M-v");
    app.wait("its own again", is_open);
    assert!(is_marked(&panes(&server)));
}

#[test]
fn beside_a_pane_the_apps_view_takes_half_of_its_room_and_a_pane_opened_there_its_place() {
    let fake = github(true);
    let (server, mut app, pane) = beside_the_pane(&fake);
    assert!(has_keys(&app));
    // Where the keys go between the two is the app's to know.
    app.key("C-w");
    app.key("h");
    app.wait("the move", |c| c.told_to == ["select-pane-left"]);
    app.stand(false, false);
    app.type_text("echo in''-pane\n");
    app.wait_text("in-pane");
    app.stand(false, true);
    app.type_text("x");
    // Going to the pane takes them from the view.
    server.ok(&["select-pane", "-t", &pane]);
    app.wait("the pane's keys", |c| !has_keys(c));
    let under = server.ok(&["capture-pane", "-t", &pane]);
    assert!(!under.lines().last().unwrap().contains('x'), "{under}");
    server.ok(&["split", "-t", &pane]);
    app.wait("it closed", is_closed);
}

#[test]
fn m_g_closes_the_apps_view_beside_a_pane_for_the_tabs_pictures() {
    let fake = github(true);
    let (server, mut app, _) = on_the_pr(&fake);
    let shot = server.dir.path().join("shot.png");
    common::four_colours(&shot, 64);
    let looks = |c: &NativeClient| {
        let boxes = c.boxes.shown.iter();
        boxes.filter(|b| matches!(b.what, What::Looks(_))).count()
    };
    server.ok(&["look", shot.to_str().unwrap()]);
    app.wait("the picture", |c| looks(c) == 1);
    app.key("M-v");
    app.wait("its view in the picture's place", |c| {
        is_open(c) && looks(c) == 0
    });
    app.stand(false, true);
    app.key("M-g");
    app.wait("the picture in the view's place", |c| {
        is_closed(c) && looks(c) == 1
    });
}

#[test]
fn a_split_in_a_terminal_leaves_the_apps_view_beside_its_pane() {
    let fake = github(true);
    let (server, mut app, _) = beside_the_pane(&fake);
    let mut terminal = server.attach(200, 36);
    terminal.wait_text("$");
    let before = panes(&server).len();
    terminal.type_text("\x1b2");
    app.settle();
    terminal.type_text("\x1bJ");
    wait_until(&server, "the split", &|p| p.len() > before);
    app.settle();
    assert!(is_open(&app) && has_keys(&app));
}

#[test]
fn a_tab_with_no_pr_opens_the_pane_view_in_the_app_too() {
    let fake = github(false);
    let server = server(&fake, json!({ "lone_pane_width": "off" }));
    let work = widgets(&server);
    let mut app = NativeClient::attach(&server, 200, 36);
    app.wait_text("$");
    new_tab(&server, &work);
    opened_beside_closed(&server, &mut app, "@ticket_view", "M-i");
    app.key("M-v");
    wait_until(&server, "the branch's CI", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
    app.settle();
    assert_eq!(app.views, []);
    // The ticket's, the app's own, goes over it, and M-v has it back.
    opened_over(&mut app, "M-i");
    app.key("M-v");
    app.wait("it closed", is_closed);
    wait_until(&server, "the branch's CI", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
}

#[test]
fn the_ticket_takes_the_place_of_the_view_a_new_tab_opened_beside_its_pane() {
    let fake = github(true);
    let server = server(&fake, json!({ "lone_pane_width": "off" }));
    let work = widgets(&server);
    let mut app = NativeClient::attach(&server, 240, 36);
    app.wait_text("$");
    let pane = new_tab(&server, &work);
    wait_until(&server, "it beside", &|p| {
        p.iter().any(|p| marked(p, "@pr_view"))
    });
    app.wait("both", |c| c.shown().len() == 2);
    app.settle();
    app.key("M-i");
    app.wait("the ticket beside the pane", |c| {
        c.view()
            .is_some_and(|v| !v.covers && v.over.to_string() == pane)
    });
    wait_until(&server, "the PR's closed", &|p| p.len() == 1);
    // Nothing opens in its place by itself from then on.
    let left = server.list()["sessions"][0]["tabs"].clone();
    let tab = left.as_array().unwrap().last().unwrap();
    assert!(tab["options"].get("@tab_beside").is_none(), "{tab}");
}

#[test]
fn the_ticket_opens_in_the_apps_own_view_in_the_prs_place() {
    let fake = github(true);
    let (_server, mut app, _) = on_the_pr(&fake);
    app.key("M-v");
    app.wait("the PR", is_open);
    app.key("M-i");
    app.wait(
        "the ticket",
        |c| matches!(c.views.last(), Some(Some(Viewed::Ticket(id))) if id.contains("12")),
    );
    app.key("M-i");
    app.wait("it closed", is_closed);
}

#[test]
fn a_view_of_the_apps_is_still_open_after_an_upgrade() {
    let fake = github(true);
    let (server, mut app, _) = on_the_pr(&fake);
    app.key("M-v");
    app.wait("its view", is_open);
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    app.wait("the new build's word", |c| c.hellos.len() == 2);
    app.wait("its view", |c| has_keys(c) && is_open(c));
    app.key("M-v");
    app.wait("it closed", is_closed);
}

#[test]
fn letting_the_tabs_ticket_go_closes_the_apps_view_of_it() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake);
    server.ok(&["set", "-t", &pane, "@tab_ticket", "acme/widgets#13"]);
    app.key("M-i");
    app.wait(
        "the ticket chosen",
        |c| matches!(c.views.last(), Some(Some(Viewed::Ticket(id))) if id == "acme/widgets#13"),
    );
    app.run("choose-ticket");
    app.wait("the list", |c| {
        format!("{:?}", c.boxes).contains("Automatic")
    });
    app.key("Enter");
    app.wait("it closed", is_closed);
}

#[test]
fn a_view_follows_the_branch_its_tab_checks_out() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake);
    app.key("M-v");
    app.wait("the PR", is_open);
    // Over its pane for want of room alone, it is told each time to go beside
    // it, for when there is room again.
    app.stand(true, true);
    server.ok(&["send-keys", "-t", &pane, "git switch -c other", "Enter"]);
    // With no PR of its own, the last stays, with nothing offered on what is
    // checked out.
    app.wait(
        "the other branch",
        |c| matches!(c.views.last(), Some(Some(Viewed::Pr { pr, own: false, .. })) if pr == PR),
    );
    assert!(app.view().is_some_and(|v| !v.covers));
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
    let (server, mut app, _) = on_the_pr(&fake);
    let link = "https://pictures.test/a.png";
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 2, image::Rgba([9, 8, 7, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let cache = Cache::at(server.home.join(".cache/switchboard"));
    cache.keep_asset(link, "png", png.get_ref()).unwrap();
    app.key("M-v");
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
    app.key("M-i");
    app.wait("the issue", |c| {
        matches!(c.views.last(), Some(Some(Viewed::Ticket(_))))
    });
    let asked = |diagrams: Vec<String>, links: Vec<String>| FromNative::View {
        tab,
        said: ViewSaid::Pictures { diagrams, links },
    };
    app.send(asked(vec![], vec![link.into()]));
    // The PR's, asked for after it, comes with none before it.
    app.key("M-v");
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
    let (server, mut app, pane) = on_the_pr(&fake);
    let tools = server.home.join("bin");
    std::fs::create_dir_all(&tools).unwrap();
    stand_in::desktop(&tools, OPENERS, &opened, &dir.0.join("clipboard"));
    app.key("M-i");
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
    app.key("M-l");
    let said = || std::fs::read_to_string(&opened).unwrap_or_default();
    app.wait("its link opened", |_| said().contains("/issues/"));
    assert!(said().contains("/issues/12"), "{}", said());
}

#[test]
fn m_u_lists_the_links_of_the_pr_in_the_apps_view_not_of_the_pane_under_it() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake);
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "echo https://under.test/a",
        "Enter",
    ]);
    app.wait_text("https://under.test/a");
    app.key("M-v");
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
    app.key("M-u");
    app.wait("the link", |c| {
        format!("{:?}", c.boxes).contains("https://docs.test/plan")
    });
    assert!(!format!("{:?}", app.boxes).contains("under.test"));
}

#[test]
fn m_d_brings_back_the_diff_under_the_apps_view() {
    let fake = github(true);
    let (server, mut app, _) = on_the_pr(&fake);
    let diff = |p: &[serde_json::Value]| {
        let its = p.iter().find(|p| p["options"]["@in_place"] == "diff")?;
        its["id"].as_str().map(str::to_string)
    };
    app.key("M-d");
    let panes = wait_until(&server, "the diff", &|p| diff(p).is_some());
    app.wait("the diff's keys", |c| {
        c.pane.map(|p| p.to_string()) == diff(&panes)
    });
    app.settle();
    opened_over(&mut app, "M-v");
    app.key("M-d");
    app.wait("it closed", is_closed);
    let after = wait_until(&server, "the diff", &|p| diff(p).is_some());
    assert_eq!(diff(&after), diff(&panes));
}

#[test]
fn the_next_tab_that_needs_you_shows_the_claude_under_the_apps_view() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake);
    let panes = wait_until(&server, "its pane", &|p| p.iter().any(|p| p["id"] == *pane));
    let pid = panes.iter().find(|p| p["id"] == *pane).unwrap()["pid"]
        .as_u64()
        .unwrap();
    session_file(&server.home, pid, json!({ "sessionId": "s" }));
    let tab = tab_of(&app);
    opened_over(&mut app, "M-v");
    server.ok(&["new-tab", "-n", "other"]);
    app.wait("another tab", |c| c.tab != Some(tab));
    let asks = json!({ "tool_name": "Bash", "tool_input": { "command": "git push" } });
    hook(&server, &pane, "PermissionRequest", asks);
    app.key("M-a");
    app.wait("the waiting tab", |c| c.tab == Some(tab));
    app.wait("its Claude shown", is_closed);
}

#[test]
fn the_behavior_map_asked_for_again_comes_out_from_under_the_apps_view() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake);
    server.ok(&["press", "behavior-map"]);
    wait_until(&server, "the map", &|p| {
        p.iter().any(|p| marked(p, "@behavior_map"))
    });
    app.wait("the map's keys", |c| {
        c.pane.is_some_and(|p| p.to_string() != pane)
    });
    app.settle();
    opened_over(&mut app, "M-v");
    server.ok(&["press", "behavior-map"]);
    app.wait("it closed", is_closed);
    wait_until(&server, "the map", &|p| {
        p.iter().any(|p| marked(p, "@behavior_map"))
    });
}

#[test]
fn a_view_a_narrowed_window_puts_over_its_pane_is_closed_for_the_pane() {
    let fake = github(true);
    let (server, mut app, pane) = on_the_pr(&fake);
    server.ok(&["press", "behavior-map"]);
    wait_until(&server, "the map", &|p| {
        p.iter().any(|p| marked(p, "@behavior_map"))
    });
    app.wait("the map's keys", |c| {
        c.pane.is_some_and(|p| p.to_string() != pane)
    });
    app.settle();
    app.key("M-v");
    app.wait("the PR over it", is_open);
    app.stand(false, true);
    app.settle();
    app.stand(true, true);
    server.ok(&["press", "behavior-map"]);
    app.wait("the map again", is_closed);
}

/// The app's view of the PR beside its pane.
fn beside_the_pane(fake: &Fake) -> (TestServer, NativeClient, String) {
    let (server, mut app, pane) = on_the_pr(fake);
    app.key("M-v");
    app.wait("its view", |c| {
        is_open(c) && c.view().is_some_and(|v| !v.covers)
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
    let beside = panes.iter().find(|p| p["id"] != pane.as_str()).unwrap();
    let both = [pane.as_str(), beside["id"].as_str().unwrap()];
    app.wait("both", |c| c.shown().iter().map(|p| p.to_string()).eq(both));
}

#[test]
fn notes_take_the_apps_views_place_beside_the_pane() {
    let fake = github(true);
    let (server, mut app, pane) = beside_the_pane(&fake);
    app.key("M-e");
    app.wait("the note in its place", is_closed);
    let panes = wait_until(&server, "the note", &|p| p.len() == 2);
    let beside = panes.iter().find(|p| p["id"] != pane.as_str()).unwrap();
    let both = [pane.as_str(), beside["id"].as_str().unwrap()];
    app.wait("both", |c| c.shown().iter().map(|p| p.to_string()).eq(both));
}
