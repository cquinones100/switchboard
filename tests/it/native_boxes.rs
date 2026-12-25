//! What a native client draws itself (src/mux/native/boxes.rs): a menu, a
//! question and a list as what they hold, the pictures and PDFs beside a
//! pane, and mission control in a window of its own, each choice doing what
//! its key does in a terminal.

use std::time::{Duration, Instant};

use crate::common::frontend::TestFrontend;
use crate::common::{self, TestServer};
#[cfg(feature = "net")]
use crate::mission::all_settings;
use crate::mission::{
    ask_where_to_send_held, slack_connector, slack_saying, slack_with, slack_with_a_message,
};
use crate::native::NativeClient;
use crate::tabs::git;
use serde_json::json;
use switchboard::mission::described::{Act, Entry, Mission};
use switchboard::mux::native::wire::{FromNative, Looks, Shown, Viewing, What, Window};
use switchboard_protocol::{frontend::Frontend, state::Part};
use switchboard_ui::describe::{self, Described, List, Menu, Question};

fn top(c: &NativeClient, window: Window) -> Option<&Shown> {
    c.boxes.shown.iter().rfind(|s| s.window == window)
}

fn menu(c: &NativeClient, window: Window) -> Option<&Menu> {
    match &top(c, window)?.what {
        What::Described(Described::Menu(m)) => Some(m),
        _ => None,
    }
}

fn question(c: &NativeClient) -> Option<&Question> {
    match &top(c, Window::Main)?.what {
        What::Described(Described::Question(q)) => Some(q),
        _ => None,
    }
}

fn list(c: &NativeClient) -> Option<&List> {
    match &top(c, Window::Main)?.what {
        What::Described(Described::List(l)) => Some(l),
        _ => None,
    }
}

fn looks(c: &NativeClient) -> Option<&Looks> {
    c.boxes.shown.iter().find_map(|s| match &s.what {
        What::Looks(l) => Some(l),
        _ => None,
    })
}

fn act(c: &mut NativeClient, window: Window, act: describe::Act) {
    let id = top(c, window).expect("a box up").id;
    c.send(FromNative::Act { id, act });
}

/// Mission control open with the keys in its window, as the server has said:
/// a client starts with the workspace in front, so waiting for that alone
/// may be done before the server moved it.
fn mission_in_front(c: &NativeClient) -> bool {
    c.mission.is_some() && c.boxes.front == Window::Mission
}

fn key(c: &mut NativeClient, key: &str) {
    c.key(key);
}

fn mission(c: &NativeClient) -> &Mission {
    c.mission.as_ref().expect("mission control open")
}

fn entries(m: &Mission) -> Vec<&Entry> {
    let sections = m.views[0].sections.iter();
    sections.flat_map(|s| &s.items).collect()
}

#[test]
fn a_list_is_searched_as_it_is_typed_in_and_a_row_does_what_its_key_does() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    for name in ["apples", "pears"] {
        let dir = server.dir.path().join(name);
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        server.ok(&["new-tab", "-d", "-n", name, "-c", &dir.to_string_lossy()]);
    }
    let every = |c: &NativeClient| list(c).is_some_and(|l| l.of == 2);
    let deadline = crate::common::deadline(std::time::Duration::from_secs(20));
    while !every(&native) {
        assert!(std::time::Instant::now() < deadline, "{:?}", list(&native));
        if list(&native).is_some() {
            key(&mut native, "Escape");
            native.wait("the list gone", |c| list(c).is_none());
        }
        server.ok(&["press", "work-on-task"]);
        native.wait("the repositories", |c| list(c).is_some());
        native.settle();
    }
    let whole = list(&native).unwrap().clone();
    // It is no part of the screen's cells.
    assert!(!native.lines().concat().contains(&whole.prompt));
    native.type_text("pear");
    native.wait("what matches", |c| {
        list(c).is_some_and(|l| l.typed.text == "pear" && l.matched == 1)
    });
    let row = list(&native).unwrap().first;
    act(&mut native, Window::Main, describe::Act::Take(row));
    native.wait("the list gone", |c| list(c).is_none());
    native.wait(
        "the form for that repository",
        |c| matches!(top(c, Window::Main), Some(b) if matches!(b.what, What::Cells(_))),
    );
}

/// The app searches a pane's rows itself, the terminal's view of them left as
/// it is.
#[test]
fn a_match_found_in_a_panes_rows_is_the_apps_to_go_to() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    let (tab, pane) = (native.tab.unwrap(), native.pane.unwrap());
    native.type_text("printf 'a zeb%sword here\\n' ra; seq 1 100\n");
    native.wait_text("100");
    server.ok(&["new-tab"]);
    native.wait("another tab", |c| c.tab != Some(tab));
    key(&mut native, "M-j");
    native.wait("the picker", mission_in_front);
    native.type_text("zebraword");
    native.wait("the one tab showing it", |c| {
        let is_typed = |m: &Mission| m.filter.as_ref().is_some_and(|f| f.text == "zebraword");
        c.mission
            .as_ref()
            .is_some_and(|m| is_typed(m) && entries(m).len() == 1)
    });
    key(&mut native, "Enter");
    native.wait("its menu", |c| menu(c, Window::Mission).is_some());
    key(&mut native, "/");
    native.type_text("Go to the match\n");
    native.wait("the match gone to", |c| {
        c.finds == [(pane, "zebraword".to_string())]
    });
    native.wait("its tab", |c| (c.tab, c.pane) == (Some(tab), Some(pane)));
}

/// Mission control's views in a menu.
fn open_views_menu(native: &mut NativeClient) {
    native.run("mission-views");
    native.wait("the menu", |c| menu(c, Window::Main).is_some());
}

#[test]
fn a_menu_takes_the_mouse_and_the_keys() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    open_views_menu(&mut native);
    let first = menu(&native, Window::Main).unwrap().clone();
    assert!(first.options.len() > 2, "{first:?}");
    act(&mut native, Window::Main, describe::Act::Go(1));
    native.wait("the second chosen", |c| {
        menu(c, Window::Main).is_some_and(|m| m.chosen == 1)
    });
    key(&mut native, "k");
    native.wait("the first chosen", |c| {
        menu(c, Window::Main).is_some_and(|m| m.chosen == 0)
    });
    native.type_text("/re");
    native.wait("a search", |c| {
        menu(c, Window::Main).is_some_and(|m| {
            m.search.as_ref().is_some_and(|s| s.text == "re") && m.options.len() < m.of
        })
    });
    act(&mut native, Window::Main, describe::Act::Close);
    native.wait("no menu", |c| menu(c, Window::Main).is_none());
}

#[test]
fn a_question_takes_enter_as_yes_and_closing_as_no() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    key(&mut native, "M-L");
    let panes = || {
        let list = server.list();
        let panes = list["sessions"][0]["tabs"][0]["panes"].as_array().unwrap();
        let commands = panes.iter().map(|p| p["command"].to_string());
        commands.collect::<Vec<_>>()
    };
    native.wait("a second pane", |c| {
        c.shown().len() == 2 && c.text_of(c.shown()[1]).concat().contains('$')
    });
    native.type_text("sleep 100\n");
    native.wait("sleep in front", |_| {
        panes().iter().any(|p| p.contains("sleep"))
    });
    let ask = |native: &mut NativeClient| {
        key(native, "M-w");
        native.wait("the question", |c| question(c).is_some());
    };
    ask(&mut native);
    let said = question(&native).unwrap().clone();
    assert_eq!(said.chosen, describe::Answer::Yes);
    act(&mut native, Window::Main, describe::Act::Close);
    native.wait("no question", |c| question(c).is_none());
    assert_eq!(panes().len(), 2);
    ask(&mut native);
    key(&mut native, "Enter");
    native.wait("the pane closed", |_| panes().len() == 1);
}

#[test]
fn look_shows_a_picture_and_a_pdf_beside_the_pane() {
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "100"}"#);
    let mut native = NativeClient::attach(&server, 220, 40);
    native.wait_text("$");
    let png = server.dir.path().join("a shot.png");
    image::RgbaImage::from_pixel(300, 200, image::Rgba([9, 8, 7, 255]))
        .save(&png)
        .unwrap();
    let pdf = server.dir.path().join("a page.pdf");
    let bytes = b"%PDF-1.4 \x00\xff not much of one".to_vec();
    std::fs::write(&pdf, &bytes).unwrap();
    server.ok(&["look", png.to_str().unwrap(), pdf.to_str().unwrap()]);
    native.wait("both", |c| looks(c).is_some_and(|l| l.items.len() == 2));
    let shown = looks(&native).unwrap().clone();
    assert_eq!((Some(shown.pane), shown.over), (native.pane, false));
    let [shot, page] = &shown.items[..] else {
        panic!("{shown:?}")
    };
    assert_eq!((shot.pdf, shot.width, shot.height), (false, 300, 200));
    assert!(shot.title.contains("a shot.png") && page.pdf);
    native.wait("the picture's pixels", |c| {
        c.pictures.iter().any(|p| (p.0, p.1) == (shot.key, 300))
    });
    assert_eq!(native.pdfs, [(page.key, bytes)]);
    // Taken, one is chosen and its menu opens, as Enter on it does.
    act(&mut native, Window::Main, describe::Act::Take(1));
    native.wait("its menu", |c| menu(c, Window::Main).is_some());
    assert_eq!(looks(&native).unwrap().chosen, Some(1));
    act(&mut native, Window::Main, describe::Act::Close);
    native.wait("the pictures' own", |c| {
        matches!(&top(c, Window::Main).unwrap().what, What::Looks(_))
    });
    act(&mut native, Window::Main, describe::Act::Close);
    native.wait("nothing", |c| looks(c).is_none());
}

#[test]
fn look_shows_a_pdf_beside_the_pane_with_the_servers_images_off() {
    let on = r#"{"lone_pane_width": "100", "server_images": false}"#;
    let server = TestServer::start_with_settings(on);
    let mut native = NativeClient::attach(&server, 220, 40);
    native.wait_text("$");
    let png = server.dir.path().join("a shot.png");
    crate::common::four_colours(&png, 64);
    let pdf = server.dir.path().join("a page.pdf");
    std::fs::write(&pdf, b"%PDF-1.4 not much of one").unwrap();
    let (png, pdf) = (png.to_str().unwrap(), pdf.to_str().unwrap());
    let (_, said, _) = server.run(&["look", pdf]);
    assert_eq!(said, "");
    native.wait("the PDF", |c| looks(c).is_some_and(|l| l.items[0].pdf));
    assert!(native.previews.is_empty());
    // A picture beside it goes where one alone does, and is said to.
    let (_, said, _) = server.run(&["look", png, pdf]);
    let words = "Opening the pictures in the app's Quick Look";
    assert!(said.starts_with(words), "{said}");
    native.wait("the picture", |c| c.previews.len() == 1);
    native.wait("the PDF alone", |c| {
        looks(c).is_some_and(|l| l.items.len() == 1 && l.items[0].pdf)
    });
    // One past what a frame holds goes to the desktop's viewer.
    let big = server.dir.path().join("big.pdf");
    let file = std::fs::File::create(&big).unwrap();
    file.set_len(64 << 20).unwrap();
    let (_, said, _) = server.run(&["look", big.to_str().unwrap()]);
    let words = "Opening in the desktop's viewer: the PDF is too large";
    assert!(said.starts_with(words), "{said}");
}

#[test]
fn m_g_says_why_a_kept_picture_isnt_brought_back_with_its_pdf() {
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "100"}"#);
    let mut native = NativeClient::attach(&server, 220, 40);
    native.wait_text("$");
    let png = server.dir.path().join("a shot.png");
    crate::common::four_colours(&png, 64);
    let pdf = server.dir.path().join("a page.pdf");
    std::fs::write(&pdf, b"%PDF-1.4 not much of one").unwrap();
    server.ok(&["look", png.to_str().unwrap(), pdf.to_str().unwrap()]);
    native.wait("both", |c| looks(c).is_some_and(|l| l.items.len() == 2));
    act(&mut native, Window::Main, describe::Act::Close);
    native.wait("neither", |c| looks(c).is_none());
    // Its images off, only the app draws the PDF.
    let off = server.run_binary(&["setting", "server_images", "off"]);
    assert_eq!(off.0, 0, "{off:?}");
    // Taken in once a picture goes elsewhere, those up closed for it.
    let shot = png.to_str().unwrap();
    let deadline = crate::common::deadline(std::time::Duration::from_secs(20));
    while !server.run(&["look", shot]).1.contains("Quick Look") {
        assert!(
            std::time::Instant::now() < deadline,
            "the setting not taken"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    native.wait("the picture elsewhere", |c| !c.previews.is_empty());
    native.wait("none up", |c| looks(c).is_none());
    key(&mut native, "M-g");
    native.wait("the PDF alone", |c| {
        looks(c).is_some_and(|l| l.items.len() == 1 && l.items[0].pdf)
    });
    native.wait("why not the picture", |c| {
        says(c, Window::Main, "doesn't draw the workspace's images")
    });
}

#[test]
fn going_to_the_notifications_opens_their_view_with_none_in_it() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    native.run("notifications");
    native.wait("mission control", mission_in_front);
    assert_eq!(mission(&native).title, "Notifications");
}

#[test]
fn mission_control_has_a_window_of_its_own_beside_the_workspaces() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", mission_in_front);
    native.wait("its window in front", |c| c.boxes.front == Window::Mission);
    let shown = mission(&native);
    assert_eq!(shown.title, "Tabs");
    assert_eq!(entries(shown).len(), 1);
    // The workspace stays as it was, and takes the keys once it is in front.
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.type_text("echo still''-here\n");
    native.wait_text("still-here");
    assert!(native.mission.is_some());
    native.send(FromNative::Front(Window::Mission));
    // A key in its window is mission control's.
    native.type_text("/nothing-is-called-this");
    native.wait("its filter", |c| {
        let m = c.mission.as_ref().unwrap();
        entries(m).is_empty() && m.filter.is_some()
    });
    key(&mut native, "Escape");
    native.wait("the tab again", |c| entries(mission(c)).len() == 1);
    // A row clicked once chosen opens its menu there, as Enter does.
    let at = entries(mission(&native))[0].at;
    native.send(FromNative::Mission(Act::RowMenu(at)));
    native.wait("its menu", |c| menu(c, Window::Mission).is_some());
    let by_mouse = menu(&native, Window::Mission).unwrap().clone();
    act(&mut native, Window::Mission, describe::Act::Close);
    native.wait("no menu", |c| menu(c, Window::Mission).is_none());
    key(&mut native, "Enter");
    native.wait("its menu", |c| menu(c, Window::Mission).is_some());
    assert_eq!(menu(&native, Window::Mission), Some(&by_mouse));
    key(&mut native, "Escape");
    native.wait("no menu", |c| menu(c, Window::Mission).is_none());
    // M-Space in the workspace goes to it; there, it closes it.
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    key(&mut native, "M-Space");
    native.wait("mission control in front", |c| {
        c.boxes.front == Window::Mission
    });
    key(&mut native, "M-Space");
    native.wait("it closed", |c| c.mission.is_none());
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    native.type_text("echo typed''-again\n");
    native.wait_text("typed-again");
}

#[test]
fn a_client_that_draws_the_views_is_told_which_to_open_and_says_what_it_shows() {
    let server = TestServer::start();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let showing = |view: &str, item: Option<&str>, filter: Option<&str>| Viewing {
        view: view.into(),
        item: item.map(str::to_string),
        filter: filter.map(str::to_string),
        others: Vec::new(),
        day: None,
    };
    server.ok(&["press", "mission-control"]);
    native.wait("its window opened", |c| c.opened.len() == 1);
    assert_eq!(native.opened[0], showing("tabs", None, None));
    // Its own keys aren't the workspace's, and M-Space closes it.
    native.type_text("q");
    key(&mut native, "M-Space");
    native.wait("it closed", |c| c.closed == 1);
    assert!(native.mission.is_none());

    // A view in front long enough is a place M-{ comes back to, as it was
    // left.
    server.ok(&["press", "mission-control"]);
    native.wait("its window again", |c| c.opened.len() == 2);
    let left = showing("notifications", None, Some("deploy"));
    native.send(FromNative::Viewing(Some(left.clone())));
    std::thread::sleep(common::deadline(Duration::from_secs(2)) - Instant::now());
    native.send(FromNative::Viewing(None));
    native.type_text("echo still''-here\n");
    native.wait_text("still-here");
    std::thread::sleep(common::deadline(Duration::from_secs(2)) - Instant::now());
    key(&mut native, "M-{");
    native.wait("the view again", |c| c.opened.len() == 3);
    assert_eq!(native.opened[2], left);

    // A tab's key goes to the tab, closing it, and says so of the one it was
    // over, so the app's sidebar has the keys no more.
    native.gone_to.clear();
    key(&mut native, "M-1");
    native.wait("it closed", |c| c.closed == 2);
    native.wait("the tab gone to", |c| !c.gone_to.is_empty());
    assert_eq!(native.gone_to[0].tab, native.tab.unwrap());
    assert_eq!(native.gone_to[0].pane, None);
    native.type_text("echo typed''-again\n");
    native.wait_text("typed-again");
}

#[test]
fn a_command_run_over_a_view_the_client_draws_reads_it_or_closes_it() {
    let server = slack_with_a_message();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    native.run("mission-slack");
    native.wait("its window on Slack", |c| c.opened.len() == 1);
    assert_eq!(native.opened[0].view, "slack");
    native.settle();
    assert!(native.boxes.shown.is_empty(), "{:?}", native.boxes.shown);

    // Reading a link reads the view, which stays.
    native.run("copy-link");
    native.wait("what it says", |c| !c.boxes.shown.is_empty());
    let said = format!("{:?}", native.boxes.shown);
    assert!(!said.contains("this pane"), "{said}");
    assert_eq!(native.closed, 0);
    // The box over the workspace has the keys.
    key(&mut native, "Escape");
    native.wait("no box", |c| c.boxes.shown.is_empty());

    native.run("search-everything");
    native.wait_text("Search");
    assert_eq!(native.closed, 1);
}

/// The tab a view names, gone to from it, has the keys though it was in
/// front: the app is told of it, and its sidebar lets them go.
#[test]
fn a_command_going_from_a_view_to_the_tab_in_front_names_it() {
    let server = slack_saying("channel", false, "a question for tab 1");
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    native.run("mission-slack");
    native.wait("its window on Slack", |c| c.opened.len() == 1);
    native.settle();
    native.gone_to.clear();
    // It names none until Slack's messages have been read.
    let deadline = common::deadline(Duration::from_secs(10));
    loop {
        native.run("go-to-mentioned-tab");
        native.wait("what it says", |c| !c.boxes.shown.is_empty());
        if !format!("{:?}", native.boxes.shown).contains("No tabs named") {
            break;
        }
        assert!(Instant::now() < deadline, "the message never came");
        key(&mut native, "Escape");
        native.wait("no box", |c| c.boxes.shown.is_empty());
    }
    native.wait("the tab gone to", |c| {
        c.closed == 1 && !c.gone_to.is_empty()
    });
    assert_eq!(native.gone_to[0].tab, native.tab.unwrap());
}

/// What the app's Tabs menu runs for the next tab that needs you.
#[test]
fn going_to_the_next_tab_that_needs_you_says_when_none_does() {
    let server = TestServer::start();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    native.run("next-needs-you");
    native.wait("what it says", |c| !c.boxes.shown.is_empty());
}

#[test]
fn a_view_with_nothing_in_it_opens_by_name_and_what_was_shown_is_seen() {
    let server = slack_with_a_message();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let item = app.item("slack", "deploy");
    native.run("mission-landing");
    native.wait("its window", |c| c.opened.len() == 1);
    assert_eq!(native.opened[0].view, "landing");
    native.settle();
    assert!(native.boxes.shown.is_empty(), "{:?}", native.boxes.shown);

    native.run("mission-slack");
    native.wait("Slack", |c| c.opened.len() == 2);
    // The app says which row it opened on.
    native.send(FromNative::Viewing(Some(Viewing {
        item: Some(item.0),
        ..native.opened[1].clone()
    })));
    native.settle();
    let seen = server.state.join("slack-seen");
    assert!(!seen.exists());
    key(&mut native, "M-1");
    native.wait("it closed", |c| c.closed == 1);
    native.wait("its messages seen", |_| seen.exists());
}

#[test]
fn a_view_the_client_draws_is_still_its_place_after_a_tab_opens_or_a_terminal_leaves() {
    let server = TestServer::start();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut terminal = server.attach(100, 30);
    terminal.wait_text("$");
    native.run("mission-settings");
    native.wait("its window", |c| c.opened.len() == 1);
    drop(terminal);
    std::thread::sleep(common::deadline(Duration::from_secs(2)) - Instant::now());
    native.settle();
    // Back goes from the view to the tab under it.
    key(&mut native, "M-{");
    native.wait("it closed", |c| c.closed == 1);
    key(&mut native, "M-}");
    native.wait("the view again", |c| c.opened.len() == 2);
    assert_eq!(native.opened[1].view, "settings");
}

#[test]
fn slacks_messages_a_filter_hid_are_still_new() {
    let server = slack_with_a_message();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let item = app.item("slack", "deploy");
    let slack = |filter: &str| Viewing {
        view: "slack".into(),
        item: Some(item.0.clone()),
        filter: Some(filter.into()),
        others: Vec::new(),
        day: None,
    };
    let seen = |name: &str| server.state.join(name).exists();
    native.send(FromNative::Viewing(Some(slack("nothing has this"))));
    native.send(FromNative::Viewing(None));
    native.settle();
    assert!(!seen("slack-seen"), "taken whole");
    assert!(!seen("slack-seen-items.json"), "some taken");
    native.send(FromNative::Viewing(Some(slack("deploy"))));
    native.send(FromNative::Viewing(None));
    native.wait("the message seen", |_| seen("slack-seen"));
}

#[test]
fn a_picker_is_still_the_servers_to_draw_for_a_client_that_draws_the_views() {
    let server = TestServer::start();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    key(&mut native, "M-j");
    native.wait("the picker", mission_in_front);
    assert!(native.opened.is_empty());
}

#[test]
fn a_picker_opened_over_the_clients_own_view_takes_the_keys() {
    let server = TestServer::start();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-control"]);
    native.wait("its own", |c| !c.opened.is_empty());
    native.run("find-tab");
    native.wait("the picker", mission_in_front);
    key(&mut native, "Escape");
    native.wait("it closed", |c| c.mission.is_none());
}

#[test]
fn going_from_tab_to_tab_in_the_workspace_leaves_mission_controls_window() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    let first = native.tab.unwrap();
    server.ok(&["new-tab"]);
    native.wait("another tab", |c| c.tab != Some(first));
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    key(&mut native, "M-Tab");
    native.wait("the last tab", |c| c.tab == Some(first));
    native.settle();
    assert!(native.mission.is_some());
    // From its own window, going to a tab leaves it, as in a terminal.
    native.send(FromNative::Front(Window::Mission));
    key(&mut native, "M-Tab");
    native.wait("it closed", |c| c.mission.is_none());
}

/// Takes the option called this from the menu over mission control.
fn pick(native: &mut NativeClient, label: &str) {
    let at = |c: &NativeClient| {
        let menu = menu(c, Window::Mission)?;
        menu.options.iter().position(|o| o.label.contains(label))
    };
    native.wait(label, |c| at(c).is_some());
    let row = at(native).unwrap();
    act(native, Window::Mission, describe::Act::Take(row));
}

#[test]
fn a_click_on_another_views_row_only_chooses_it() {
    let server = slack_with_a_message();
    let choice = r#"{"views": ["tabs", "slack"], "layout": "side"}"#;
    std::fs::write(server.state.join("mission-grid.json"), choice).unwrap();
    let mut native = NativeClient::attach(&server, 200, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", mission_in_front);
    key(&mut native, "m");
    pick(&mut native, "Several views at once");
    native.wait("the views to pick", |c| {
        top(c, Window::Mission).is_some() && menu(c, Window::Mission).is_none()
    });
    key(&mut native, "Enter");
    native.wait("two views, the message in the other", |c| {
        let m = mission(c);
        m.views.len() == 2 && m.views[0].front && !m.views[1].sections.is_empty()
    });
    let slack = mission(&native).views[1].clone();
    let at = slack
        .sections
        .iter()
        .flat_map(|s| &s.items)
        .next()
        .unwrap()
        .at;
    native.send(FromNative::Mission(Act::CellRow(slack.cell, at)));
    native.wait("its keys", |c| mission(c).views[1].front);
    native.settle();
    assert_eq!(mission(&native).views[1].chosen, at);
    assert!(top(&native, Window::Mission).is_none(), "no menu");
    native.send(FromNative::Mission(Act::Row(at)));
    native.wait("its menu", |c| menu(c, Window::Mission).is_some());
}

#[test]
fn what_follows_a_send_opens_where_it_was_started_and_leaves_the_keys() {
    let server = slack_with_a_message();
    let calls = slack_connector(
        &server,
        "mcp__claude_ai_Slack__slack_send_message_draft",
        "attached_draft_exists",
        true,
    );
    // Slack answers once the prompt is read from here.
    let made = std::process::Command::new("mkfifo").arg(&calls).status();
    assert!(made.unwrap().success());
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-slack"]);
    native.wait("the message", |c| {
        c.mission.as_ref().is_some_and(|m| !entries(m).is_empty())
    });
    key(&mut native, "Enter");
    pick(&mut native, "Reply in Ben's thread");
    native.wait("the reply box", |c| {
        top(c, Window::Mission).is_some() && menu(c, Window::Mission).is_none()
    });
    let reply = top(&native, Window::Mission).unwrap().id;
    native.type_text("On it");
    key(&mut native, "Enter");
    native.wait("it being sent", |c| {
        top(c, Window::Mission).is_some_and(|b| b.id != reply)
    });
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    assert!(!std::fs::read_to_string(&calls).unwrap().is_empty());
    native.wait("what Slack said, over mission control", |c| {
        menu(c, Window::Mission)
            .is_some_and(|m| m.options.iter().any(|o| o.label.contains("Take me to it")))
    });
    assert_eq!(native.boxes.front, Window::Main);
    assert!(top(&native, Window::Main).is_none());
    native.type_text("echo still''-typing\n");
    native.wait_text("still-typing");
}

#[test]
fn a_wait_in_each_window_ends_in_its_own() {
    let server = slack_with("mention", true);
    // Another message, whose notification is still there once the first's
    // menu has been opened.
    let kept = server.state.join("slack.json");
    let text = std::fs::read_to_string(&kept).unwrap();
    let mut found: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut other = found["items"][0].clone();
    let ts = other["ts"].as_str().unwrap().replace(".000100", ".000200");
    (other["ts"], other["channel"], other["where"]) = (ts.into(), "C2".into(), "#web".into());
    found["items"].as_array_mut().unwrap().push(other);
    std::fs::write(&kept, found.to_string()).unwrap();
    let calls = slack_connector(
        &server,
        "mcp__claude_ai_Slack__slack_send_message_draft",
        "attached_draft_exists",
        true,
    );
    let made = std::process::Command::new("mkfifo").arg(&calls).status();
    assert!(made.unwrap().success());
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-slack"]);
    native.wait("the message", |c| {
        c.mission.as_ref().is_some_and(|m| entries(m).len() > 1)
    });
    key(&mut native, "Enter");
    pick(&mut native, "Reply");
    native.wait("the reply box", |c| {
        top(c, Window::Mission).is_some() && menu(c, Window::Mission).is_none()
    });
    let reply = top(&native, Window::Mission).unwrap().id;
    native.type_text("On it");
    // Closing the window asks before the reply is lost.
    native.send(FromNative::Mission(Act::Close));
    native.wait("the question", |c| {
        top(c, Window::Mission)
            .is_some_and(|b| matches!(b.what, What::Described(Described::Question(_))))
    });
    act(&mut native, Window::Mission, describe::Act::No);
    native.wait("the reply still", |c| {
        top(c, Window::Mission).is_some_and(|b| b.id == reply)
    });
    key(&mut native, "Enter");
    native.wait("it being sent", |c| {
        top(c, Window::Mission).is_some_and(|b| b.id != reply)
    });
    let sending = top(&native, Window::Mission).unwrap().id;
    // Nothing closes the window until it ends.
    native.send(FromNative::Mission(Act::Close));
    // A link opened from the workspace meanwhile.
    let link = "https://example.slack.com/archives/C1/p1700000000000100";
    let tab = native.tab.unwrap().to_string();
    server.ok(&["set", "-t", &tab, "@tab_slack", link]);
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    native.run("open-slack-message");
    native.wait("the link opening", |c| top(c, Window::Main).is_some());
    key(&mut native, "Escape");
    native.wait("no box", |c| top(c, Window::Main).is_none());
    let still = top(&native, Window::Mission).map(|b| b.id);
    assert_eq!(still, Some(sending), "the send still waits");
    assert!(!std::fs::read_to_string(&calls).unwrap().is_empty());
    native.wait("what Slack said, over mission control", |c| {
        menu(c, Window::Mission)
            .is_some_and(|m| m.options.iter().any(|o| o.label.contains("Take me to it")))
    });
    assert_eq!(native.boxes.front, Window::Main);
    assert!(top(&native, Window::Main).is_none());
    // The reply's text is behind that, asked about before it is lost, and
    // gone with the window rather than up over the workspace.
    native.send(FromNative::Mission(Act::Close));
    native.wait("the question", |c| {
        top(c, Window::Mission)
            .is_some_and(|b| matches!(b.what, What::Described(Described::Question(_))))
    });
    act(&mut native, Window::Mission, describe::Act::Yes);
    native.wait("the window closed", |c| c.mission.is_none());
    native.settle();
    // What the link opened before says of itself may still be up.
    let only_said = |b: &Shown| matches!(b.what, What::Described(Described::Message(_)));
    assert!(
        native.boxes.shown.iter().all(only_said),
        "{:?}",
        native.boxes
    );
}

/// "Ask Claude where to send this" on the Slack message, asked in mission
/// control's window and answered once the workspace has the keys: the picker
/// is over mission control, and what is typed goes to the shell.
fn a_tab_is_asked_for_in_its_window(result: &str, is_error: bool) {
    let (server, _terminal, given) = ask_where_to_send_held(result, is_error);
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    key(&mut native, "M-Space");
    native.wait("mission control", mission_in_front);
    let groups = mission(&native).groups.clone();
    let mut views = groups.into_iter().flat_map(|g| g.views);
    let slack = views.find(|v| v.title == "Slack").unwrap();
    native.send(FromNative::Mission(Act::View(slack.place)));
    native.wait("the message", |c| {
        mission(c).title == "Slack" && !entries(mission(c)).is_empty()
    });
    key(&mut native, "Enter");
    pick(&mut native, "Ask Claude where to send this");
    native.wait("Claude being asked", |c| {
        top(c, Window::Mission).is_some() && menu(c, Window::Mission).is_none()
    });
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    std::fs::remove_file(given.with_extension("held")).unwrap();
    native.wait("the tabs to send it to", |c| {
        let own = c.boxes.shown.iter().filter(|b| b.window == Window::Mission);
        own.clone()
            .any(|b| matches!(&b.what, What::Described(Described::List(l)) if l.title.contains("Send to")))
    });
    assert_eq!(native.boxes.front, Window::Main);
    assert!(top(&native, Window::Main).is_none());
    assert!(native.mission.is_some());
    native.type_text("echo still''-typing\n");
    native.wait_text("still-typing");
}

#[test]
fn the_tab_claude_was_asked_for_is_picked_in_the_window_it_was_asked_in() {
    a_tab_is_asked_for_in_its_window(r#"[{"tab": 3, "why": "It is on ABC-3."}]"#, false);
}

#[test]
fn no_answer_from_claude_leaves_the_picker_in_the_window_it_was_asked_in() {
    a_tab_is_asked_for_in_its_window("Not logged in", true);
}

/// Whether the window's top box says `words`.
fn says(c: &NativeClient, window: Window, words: &str) -> bool {
    top(c, window).is_some_and(|b| format!("{:?}", b.what).contains(words))
}

#[test]
fn how_a_sync_by_hand_went_is_said_in_the_window_that_asked() {
    let server = TestServer::start_with_settings(r#"{"tips": false}"#);
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    key(&mut native, "M-Space");
    native.wait("mission control", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    server.ok(&["press", "sync-your-files"]);
    native.send(FromNative::Front(Window::Mission));
    native.wait("how it went, over the workspace", |c| {
        says(c, Window::Main, "(files.json)")
    });
    assert_eq!(native.boxes.front, Window::Mission);
    assert!(top(&native, Window::Mission).is_none());
}

#[test]
fn a_picture_over_a_pane_opens_in_the_workspace_and_leaves_mission_controls_keys() {
    let server = TestServer::start_with_settings(r#"{"tips": false}"#);
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    key(&mut native, "M-Space");
    native.wait("mission control", mission_in_front);
    let file = server.dir.path().join("shot.png");
    crate::common::four_colours(&file, 64);
    let list = server.list();
    let pane = list["sessions"][0]["tabs"][0]["panes"][0]["id"].clone();
    let pane = pane.as_str().unwrap();
    server.ok(&["picture", "-t", pane, file.to_str().unwrap()]);
    // Drawn over its pane, among the workspace's cells.
    native.wait_text("shot.png  Esc back");
    assert_eq!(native.boxes.front, Window::Mission);
    assert!(top(&native, Window::Mission).is_none());
    key(&mut native, "Escape");
    native.wait("mission control closed by its key", |c| c.mission.is_none());
    native.wait_text("shot.png  Esc back");
}

#[test]
fn a_picture_is_over_its_pane_alone_and_leaves_the_others_their_keys() {
    let server = TestServer::start_with_settings(r#"{"tips": false}"#);
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    let pane = native.pane.unwrap();
    native.run("split-right");
    native.wait("the split", |c| {
        c.pane != Some(pane) && c.shown().len() == 2
    });
    let other = native.pane.unwrap();
    native.focus(pane);
    let file = server.dir.path().join("shot.png");
    crate::common::four_colours(&file, 64);
    server.ok(&["picture", "-t", &pane.to_string(), file.to_str().unwrap()]);
    let picture = |c: &NativeClient| {
        c.boxes.shown.iter().find_map(|s| match &s.what {
            What::Cells(cells) => cells.seat.map(|seat| (seat, cells.cols)),
            _ => None,
        })
    };
    native.wait("the picture with the keys", |c| {
        picture(c).is_some_and(|(seat, cols)| {
            (seat.pane, seat.has_keys) == (Some(pane), true) && cols <= 80
        })
    });
    native.focus(other);
    native.wait("the picture without them", |c| {
        picture(c).is_some_and(|(seat, _)| !seat.has_keys)
    });
    native.type_text("echo ty''ped\n");
    native.wait_text("typed");
    assert!(picture(&native).is_some());
}

#[test]
fn how_a_layouts_restore_went_is_said_in_the_window_that_asked() {
    let server = TestServer::start_with_settings(r#"{"tips": false}"#);
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    key(&mut native, "M-Space");
    native.wait("mission control", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    // Read only once the test writes it.
    let save = server.state.join("layout.json.start");
    let _ = std::fs::remove_file(&save);
    let made = std::process::Command::new("mkfifo").arg(&save).status();
    assert!(made.unwrap().success());
    server.ok(&["press", "restore-layout"]);
    native.send(FromNative::Front(Window::Mission));
    native.wait("mission control in front", |c| {
        c.boxes.front == Window::Mission
    });
    std::fs::write(&save, "no layout").unwrap();
    native.wait("why not, over the workspace", |c| {
        says(c, Window::Main, "The layout wasn't restored")
    });
    assert_eq!(native.boxes.front, Window::Mission);
    assert!(top(&native, Window::Mission).is_none());
}

#[test]
fn a_message_in_one_window_leaves_the_others_wait_up() {
    let server = TestServer::start_with_settings(r#"{"tips": false}"#);
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["remote", "add", "origin", "ssh://nowhere/x.git"]);
    // A fetch that ends, refused, once the test says so.
    let go = server.dir.path().join("go");
    let ssh = format!("sh -c 'while [ ! -e {go:?} ]; do sleep 0.05; done; exit 1'");
    git(&repo, &["config", "core.sshCommand", &ssh]);
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    let home = native.tab;
    server.ok(&["new-tab", "-c", repo.to_str().unwrap()]);
    native.wait("the repository's tab", |c| c.tab != home);
    key(&mut native, "M-Space");
    native.wait("mission control", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    server.ok(&["press", "update-main"]);
    native.wait("the wait", |c| says(c, Window::Main, "Updating main"));
    native.send(FromNative::Front(Window::Mission));
    native.wait("mission control in front", mission_in_front);
    server.ok(&["press", "sync-your-files"]);
    native.wait("a message there", |c| {
        says(c, Window::Mission, "(files.json)")
    });
    assert!(
        says(&native, Window::Main, "Updating main"),
        "it waits on: {:?}",
        native.boxes
    );
    std::fs::write(&go, "").unwrap();
    native.wait_text("Update main");
    assert_eq!(native.boxes.front, Window::Mission);
}

#[test]
fn a_restart_refused_is_said_in_the_window_that_asked() {
    use std::os::unix::fs::PermissionsExt;
    let (server, bin) = TestServer::start_from_copy();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    key(&mut native, "M-Space");
    native.wait("mission control", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    // A build that answers only once the test says so, and can't take over.
    let go = server.dir.path().join("go");
    let script = format!(
        "#!/bin/sh\nwhile [ ! -e {:?} ]; do sleep 0.05; done\nexit 1\n",
        go
    );
    std::fs::remove_file(&bin).unwrap();
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, PermissionsExt::from_mode(0o755)).unwrap();
    server.ok(&["press", "upgrade"]);
    native.send(FromNative::Front(Window::Mission));
    native.wait("mission control in front", |c| {
        c.boxes.front == Window::Mission
    });
    std::fs::write(&go, "").unwrap();
    native.wait("why not, over the workspace", |c| {
        says(c, Window::Main, "goes on as it was")
    });
    assert_eq!(native.boxes.front, Window::Mission);
    assert!(top(&native, Window::Mission).is_none());
}

#[cfg(feature = "net")]
#[test]
fn a_notification_linear_keeps_unread_is_said_in_the_window_that_asked() {
    use crate::common::http::{Fake, Reply};
    let held = std::sync::Arc::new(std::sync::Mutex::new(()));
    let waits = held.clone();
    let linear = Fake::linear("test-key", move |request| {
        let query = request.query();
        if query.contains("notificationUpdate") {
            drop(waits.lock());
            let refused = serde_json::json!({ "errors": [{ "message": "not today" }] });
            return Some(Reply::json(200, refused));
        }
        query.contains("notifications(").then(|| {
            let one = serde_json::json!({ "id": "n1", "type": "issueAssignedToYou",
                "createdAt": jiff::Timestamp::now().to_string(),
                "actor": { "id": "u-ana", "name": "Ana" }, "comment": null,
                "issue": { "identifier": "ABC-8", "title": "Count the requests",
                    "url": "https://linear.app/acme/issue/ABC-8" } });
            let all = serde_json::json!({ "data": { "notifications": { "nodes": [one] } } });
            Reply::json(200, all)
        })
    });
    let on = serde_json::json!({ "linear": true, "view_inbox": true, "photos": false });
    let server = TestServer::start_with_env_and_settings(
        &[
            ("LINEAR_API_KEY", "test-key"),
            ("SWITCHBOARD_LINEAR_API", &linear.graphql_url()),
        ],
        &all_settings(on).to_string(),
    );
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-inbox"]);
    native.wait("the notification", |c| {
        c.mission.as_ref().is_some_and(|m| !entries(m).is_empty())
    });
    key(&mut native, "Enter");
    native.wait("its menu", |c| menu(c, Window::Mission).is_some());
    let holds = held.lock().unwrap();
    key(&mut native, "Escape");
    native.wait("the menu closed", |c| top(c, Window::Mission).is_none());
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    drop(holds);
    native.wait("why, over mission control", |c| {
        says(c, Window::Mission, "Couldn't mark it read in Linear")
    });
    assert_eq!(native.boxes.front, Window::Main);
    assert!(top(&native, Window::Main).is_none());
}

#[cfg(feature = "net")]
#[test]
fn what_github_answers_opens_in_the_window_it_was_asked_for_in() {
    use crate::common::http::{Fake, Reply};
    let held = std::sync::Arc::new(std::sync::Mutex::new(()));
    let waits = held.clone();
    let github = Fake::github("test-token", move |request| {
        drop(waits.lock());
        let text = request.text();
        // A contributor's PR, ready for review, that can't be read again.
        if text.contains("isCrossRepository maintainerCanModify") {
            let none = serde_json::json!({ "data": { "repository": { "pullRequest": null } } });
            return Some(Reply::json(200, none));
        }
        if text.contains("pullRequest(number:") {
            let pr = serde_json::json!({ "number": 11, "title": "Old work", "state": "OPEN",
                "url": "https://github.com/acme/widgets/pull/11", "isDraft": false,
                "baseRefName": "main", "headRefName": "old" });
            let found = serde_json::json!({ "data": { "repository": { "pullRequest": pr } } });
            return Some(Reply::json(200, found));
        }
        if text.contains("states: OPEN") && !text.contains("issues(") {
            let pr = serde_json::json!({ "number": 7, "title": "Add a theme", "state": "OPEN",
                "url": "https://github.com/acme/widgets/pull/7", "isDraft": false,
                "baseRefName": "main", "headRefName": "topic", "isCrossRepository": true,
                "author": { "login": "someone" } });
            let listed = serde_json::json!({ "data": { "repository": { "pullRequests": { "nodes": [pr] } } } });
            return Some(Reply::json(200, listed));
        }
        let asked = request.path() == "/graphql" && text.contains("issues(states: OPEN");
        asked.then(|| {
            let issue = serde_json::json!({ "number": 12, "title": "An issue", "assignees": { "nodes": [] } });
            Reply::json(
                200,
                serde_json::json!({ "data": { "viewer": { "login": "me" },
                    "repository": { "issues": { "nodes": [issue] } } } }),
            )
        })
    });
    let server = TestServer::start_with_env(&[
        ("GH_TOKEN", "test-token"),
        ("SWITCHBOARD_GITHUB_GRAPHQL", &github.graphql_url()),
        ("SWITCHBOARD_GITHUB_API", &github.url),
    ]);
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    let origin = "https://github.com/acme/widgets.git";
    git(&repo, &["remote", "add", "origin", origin]);
    std::fs::create_dir_all(repo.join(".claude/skills/review-pr")).unwrap();
    std::fs::write(repo.join(".claude/skills/review-pr/SKILL.md"), "x").unwrap();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    let first = native.tab;
    server.ok(&["new-tab", "-c", repo.to_str().unwrap()]);
    native.wait("the repository's tab", |c| c.tab != first);
    native.wait_text("$");
    let holds = held.lock().unwrap();
    server.ok(&["press", "work-on-issue"]);
    native.wait("the repositories", |c| list(c).is_some());
    key(&mut native, "Enter");
    native.wait("the repository picked", |c| list(c).is_none());
    key(&mut native, "M-Space");
    native.wait("mission control in front", |c| {
        c.mission.is_some() && c.boxes.front == Window::Mission
    });
    drop(holds);
    native.wait("the issues, over the workspace", |c| {
        list(c).is_some_and(|l| l.rows.iter().any(|r| r.text.contains("#12 An issue")))
    });
    assert_eq!(native.boxes.front, Window::Mission);
    assert!(top(&native, Window::Mission).is_none());
    // What a view's command says once GitHub answers, the same.
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    for _ in 0..3 {
        key(&mut native, "Escape");
    }
    native.wait("no box", |c| top(c, Window::Main).is_none());
    let holds = held.lock().unwrap();
    server.ok(&["press", "copy-pr-number"]);
    native.send(FromNative::Front(Window::Mission));
    native.wait("mission control in front", |c| {
        c.boxes.front == Window::Mission
    });
    assert!(top(&native, Window::Main).is_none(), "not answered yet");
    drop(holds);
    native.wait("the answer, over the workspace", |c| {
        top(c, Window::Main).is_some()
    });
    assert_eq!(native.boxes.front, Window::Mission);
    assert!(top(&native, Window::Mission).is_none());
    // An answer that waits again: a PR looked up by its number, then its
    // worktree, which can't be made.
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    key(&mut native, "Escape");
    native.wait("no box", |c| top(c, Window::Main).is_none());
    server.ok(&["press", "review-pr"]);
    native.wait("the PRs", |c| {
        list(c).is_some_and(|l| l.rows.iter().any(|r| r.text.contains("#7 Add a theme")))
    });
    let holds = held.lock().unwrap();
    native.type_text("#11");
    key(&mut native, "Enter");
    native.wait("the number taken", |c| list(c).is_none());
    native.send(FromNative::Front(Window::Mission));
    native.wait("mission control in front", |c| {
        c.boxes.front == Window::Mission
    });
    drop(holds);
    native.wait("why not, over the workspace", |c| {
        top(c, Window::Main).is_some_and(|b| {
            matches!(&b.what, What::Described(Described::Message(m))
                if format!("{m:?}").contains("Couldn't check out PR #11"))
        })
    });
    assert_eq!(native.boxes.front, Window::Mission);
    assert!(top(&native, Window::Mission).is_none());
}

#[test]
fn a_scroll_in_a_window_behind_leaves_the_keys_where_they_are() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    let long: Vec<String> = (0..60).map(|n| format!("line {n}")).collect();
    server.ok(&["say", &long.join("\n")]);
    let row = |c: &NativeClient| match &top(c, Window::Main)?.what {
        What::Described(Described::Message(m)) => Some(m.top),
        _ => None,
    };
    native.wait("the message", |c| row(c) == Some(0));
    key(&mut native, "x");
    native.wait("no message", |c| row(c).is_none());
    server.ok(&["press", "mission-control"]);
    native.wait("mission control in front", |c| {
        c.mission.is_some() && c.boxes.front == Window::Mission
    });
    // Mission control's pane, from the workspace.
    native.wait("mission control in front", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    native.send(FromNative::Mission(Act::Scroll(3)));
    native.type_text("echo still''-typed\n");
    native.wait_text("still-typed");
    assert_eq!(native.boxes.front, Window::Main);
    // A message in the workspace, from mission control.
    server.ok(&["say", &long.join("\n")]);
    native.wait("the message", |c| row(c) == Some(0));
    native.send(FromNative::Front(Window::Mission));
    native.wait("mission control in front", |c| {
        c.boxes.front == Window::Mission
    });
    act(&mut native, Window::Main, describe::Act::Go(3));
    native.wait("its fourth row", |c| row(c) == Some(3));
    assert_eq!(native.boxes.front, Window::Mission);
}

#[test]
fn closing_mission_control_leaves_a_box_in_the_workspace() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    open_views_menu(&mut native);
    let kept = top(&native, Window::Main).unwrap().id;
    server.ok(&["press", "mission-control"]);
    native.wait("mission control in front", |c| {
        c.boxes.front == Window::Mission
    });
    native.type_text("m");
    native.wait("its own menu", |c| menu(c, Window::Mission).is_some());
    native.send(FromNative::Mission(Act::Close));
    native.wait("it closed", |c| c.mission.is_none());
    native.settle();
    assert_eq!(top(&native, Window::Main).map(|s| s.id), Some(kept));
}

#[test]
fn every_mission_control_view_is_described() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", mission_in_front);
    let groups = mission(&native).groups.clone();
    let views: Vec<_> = groups.into_iter().flat_map(|g| g.views).collect();
    assert!(views.len() > 8, "{views:?}");
    for named in views {
        let at = |c: &NativeClient| {
            c.mission.as_ref().is_some_and(|m| {
                let [v] = &m.views[..] else { return false };
                let holds = !v.sections.is_empty() || !v.says.is_empty();
                m.title == named.title && v.title == named.title && holds
            })
        };
        native.send(FromNative::Mission(Act::View(named.place)));
        native.wait(&named.title, at);
        let own = matches!(named.title.as_str(), "Settings" | "Keys");
        assert_eq!(mission(&native).views[0].own, own, "{}", named.title);
        if named.title == "Settings" {
            native.wait("the settings", |c| entries(mission(c)).len() > 20);
        }
    }
    // Its keys go to the list of views and back.
    let title = mission(&native).title.clone();
    native.send(FromNative::Mission(Act::ViewsFilter));
    native.type_text("sett");
    native.wait("the views found", |c| {
        let named: usize = mission(c).groups.iter().map(|g| g.views.len()).sum();
        named == 1
    });
    key(&mut native, "Escape");
    native.wait("every view", |c| mission(c).groups.len() > 1);
    assert_eq!(mission(&native).title, title);
}

#[test]
fn a_box_drawn_only_as_cells_is_cut_out_over_mission_control() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    key(&mut native, "M-/");
    native.wait("the keys", |c| {
        let m = c.mission.as_ref();
        m.is_some_and(|m| m.title == "Keys" && !entries(m).is_empty())
    });
    native.type_text("m");
    native.wait("the view's menu", |c| menu(c, Window::Mission).is_some());
    act(&mut native, Window::Mission, describe::Act::Take(0));
    native.wait("the box", |c| {
        top(c, Window::Mission).is_some_and(|s| matches!(s.what, What::Cells(_)))
    });
    let shown = top(&native, Window::Mission).unwrap();
    let What::Cells(cells) = &shown.what else {
        unreachable!()
    };
    assert!(cells.cols < 180 && cells.rows < 60 && !cells.lines.is_empty());
    key(&mut native, "Escape");
    native.wait("it closed", |c| top(c, Window::Mission).is_none());
}

#[test]
fn a_click_outside_a_box_drawn_as_cells_is_the_boxs_own() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", mission_in_front);
    server.ok(&["press", "new-routine"]);
    let says = |c: &NativeClient, words: &str| {
        top(c, Window::Mission).is_some_and(|s| match &s.what {
            What::Cells(cells) => cells.lines.iter().any(|line| {
                let text: String = line.runs.iter().map(|r| r.cells.concat()).collect();
                text.contains(words)
            }),
            _ => false,
        })
    };
    native.wait("the box", |c| says(c, "New routine"));
    native.type_text("Words");
    native.wait("what was typed", |c| says(c, "Words"));
    // It asks before what was typed is lost.
    act(&mut native, Window::Mission, describe::Act::Close);
    native.settle();
    assert!(says(&native, "Words"));
    act(&mut native, Window::Mission, describe::Act::Close);
    native.wait("it closed", |c| top(c, Window::Mission).is_none());
    // So does closing the window, or a command that would.
    server.ok(&["press", "new-routine"]);
    native.wait("the box again", |c| says(c, "New routine"));
    native.type_text("Words");
    native.wait("what was typed again", |c| says(c, "Words"));
    let asks = |c: &NativeClient| {
        top(c, Window::Mission)
            .is_some_and(|s| matches!(s.what, What::Described(Described::Question(_))))
    };
    for closes in [None, Some("new-tab"), Some("tab-back"), Some("tab-trail")] {
        match closes {
            Some(name) => native.run(name),
            None => native.send(FromNative::Mission(Act::Close)),
        }
        native.wait("the question", asks);
        act(&mut native, Window::Mission, describe::Act::No);
        native.wait("what was typed still", |c| says(c, "Words"));
    }
    native.send(FromNative::Mission(Act::Close));
    native.wait("the question again", asks);
    act(&mut native, Window::Mission, describe::Act::Yes);
    native.wait("the window closed", |c| {
        c.mission.is_none() && c.boxes.front == Window::Main
    });
}

#[test]
fn views_picked_and_not_shown_are_asked_about_before_mission_control_closes() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", mission_in_front);
    key(&mut native, "m");
    native.wait("its menu", |c| menu(c, Window::Mission).is_some());
    pick(&mut native, "Several views at once");
    native.wait("the box", |c| {
        top(c, Window::Mission).is_some_and(|s| matches!(s.what, What::Cells(_)))
    });
    let asks = |c: &NativeClient| {
        top(c, Window::Mission)
            .is_some_and(|s| matches!(s.what, What::Described(Described::Question(_))))
    };
    key(&mut native, "Space");
    native.send(FromNative::Mission(Act::Close));
    native.wait("the question", asks);
    act(&mut native, Window::Mission, describe::Act::Yes);
    native.wait("the window closed", |c| c.mission.is_none());
}

#[test]
fn how_much_the_app_lays_out_is_not_you_typing() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", mission_in_front);
    let mut other = NativeClient::attach(&server, 120, 30);
    other.wait_text("$");
    other.type_text("echo in''-use\n");
    other.wait_text("in-use");
    native.send(FromNative::Mission(Act::Fits { last: 4, rows: 9 }));
    native.settle();
    // What names no client goes to the one used last.
    server.ok(&["press", "mission-control"]);
    other.wait("mission control", mission_in_front);
}

#[test]
fn mission_control_and_a_box_left_open_close_with_an_upgrade() {
    let (server, _bin) = TestServer::start_from_copy();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", mission_in_front);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    server.ok(&["press", "close-tab"]);
    native.wait("the question", |c| question(c).is_some());
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    native.wait("both closed", |c| {
        c.mission.is_none() && c.boxes.shown.is_empty()
    });
}

#[test]
fn a_message_taller_than_the_screen_scrolls() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 20);
    native.wait_text("$");
    let long: Vec<String> = (0..60).map(|n| format!("line {n}")).collect();
    server.ok(&["say", &long.join("\n")]);
    let message = |c: &NativeClient| match &top(c, Window::Main)?.what {
        What::Described(Described::Message(m)) => Some((m.top, m.last)),
        _ => None,
    };
    native.wait("the message", |c| message(c).is_some());
    let (at, last) = message(&native).unwrap();
    assert!(at == 0 && last > 30, "{last}");
    key(&mut native, "j");
    native.wait("a row down", |c| message(c) == Some((1, last)));
    act(&mut native, Window::Main, describe::Act::Go(last + 9));
    native.wait("its end", |c| message(c) == Some((last, last)));
    key(&mut native, "x");
    native.wait("nothing", |c| message(c).is_none());
}

#[test]
fn a_box_over_the_pictures_takes_their_keys() {
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "100"}"#);
    let mut native = NativeClient::attach(&server, 220, 40);
    native.wait_text("$");
    let png = server.dir.path().join("a shot.png");
    image::RgbaImage::from_pixel(30, 20, image::Rgba([9, 8, 7, 255]))
        .save(&png)
        .unwrap();
    server.ok(&["look", png.to_str().unwrap()]);
    native.wait("the picture", |c| looks(c).is_some());
    act(&mut native, Window::Main, describe::Act::Go(0));
    native.wait("it chosen", |c| looks(c).unwrap().chosen == Some(0));
    server.ok(&["press", "rename-tab"]);
    // What is typed is the box's, so the picture has no keys to take.
    native.wait("the box over it", |c| {
        looks(c).is_some_and(|l| l.chosen.is_none())
    });
    key(&mut native, "Escape");
    native.wait("the picture alone", |c| {
        looks(c).is_some_and(|l| l.chosen == Some(0))
    });
}

#[test]
fn pictures_are_shown_in_the_tab_they_are_for_as_the_app_goes_to_it() {
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "100"}"#);
    let mut native = NativeClient::attach(&server, 220, 40);
    native.wait_text("$");
    let (tab, pane) = (native.tab.unwrap(), native.pane.unwrap());
    server.ok(&["new-tab"]);
    native.wait("another tab", |c| c.tab != Some(tab));
    let png = server.dir.path().join("a shot.png");
    crate::common::four_colours(&png, 64);
    server.ok(&["look", "-t", &pane.to_string(), png.to_str().unwrap()]);
    native.settle();
    assert!(looks(&native).is_none());
    native.go(tab);
    native.wait("the picture", |c| looks(c).is_some_and(|l| l.pane == pane));
}

#[test]
fn a_box_with_no_description_comes_alone_as_cells_at_the_apps_size() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 120, 30);
    native.wait_text("$");
    native.run("search-everything");
    let cells = |c: &NativeClient| match &top(c, Window::Main)?.what {
        What::Cells(cells) => Some(cells.clone()),
        _ => None,
    };
    native.wait("the search", |c| cells(c).is_some());
    let held = cells(&native).unwrap();
    assert!(held.cols <= 120 && held.rows <= 30, "{held:?}");
    let text = |c: &NativeClient| {
        let lines = cells(c).map(|c| c.lines).unwrap_or_default();
        let rows = lines.iter().flat_map(|l| &l.runs);
        rows.map(|r| r.cells.concat()).collect::<String>()
    };
    // None of what is behind it.
    assert!(!text(&native).contains('$'), "{}", text(&native));
    native.type_text("words");
    native.wait("what is typed", |c| text(c).contains("words"));
    key(&mut native, "Escape");
    native.wait("it closed", |c| top(c, Window::Main).is_none());
}

#[test]
fn todays_calendar_changes_are_seen_only_with_today_in_front() {
    let server = TestServer::start_with_settings(r#"{"view_calendar": true}"#);
    let now = jiff::Zoned::now();
    let date = now.date();
    let planned = |hour: u32| {
        let event = json!({"title": "Planning", "start": format!("{date}T{hour}:00:00"),
            "end": format!("{date}T{hour}:30:00"), "you": "going"});
        let day = json!({"date": date.to_string(), "updated": now.timestamp().as_millisecond(),
            "events": [event]});
        std::fs::write(server.state.join("calendar.json"), day.to_string()).unwrap();
    };
    planned(15);
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let seen_in = server.state.join("calendar-seen.json");
    let showing = |day: Option<String>| {
        FromNative::Viewing(Some(Viewing {
            view: "calendar".into(),
            item: None,
            filter: None,
            others: Vec::new(),
            day,
        }))
    };
    // The first look at a day is the server's own, which says nothing.
    let until = common::deadline(Duration::from_secs(15));
    while !seen_in.exists() {
        assert!(Instant::now() < until, "the day never read");
        std::thread::sleep(Duration::from_millis(50));
    }
    let seen = || std::fs::read_to_string(&seen_in).unwrap();
    let before = seen();
    planned(16);
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    app.item("notifications", "Planning");
    let tomorrow = Some(date.tomorrow().unwrap().to_string());
    native.send(showing(tomorrow.clone()));
    native.send(FromNative::Viewing(None));
    native.settle();
    assert_eq!(seen(), before, "today was never on screen");
    // From today to another day, with nothing chosen in either.
    native.send(showing(None));
    native.send(showing(tomorrow));
    native.settle();
    assert_ne!(seen(), before);
}
