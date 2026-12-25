//! The core protocol on the server's socket (src/mux/frontends), against a
//! server of the test's own: a frontend that speaks the protocol crate's own
//! types, a frame a message (`wire.rs`). A shell stands in for Claude, as in
//! phone.rs.

use crate::common;

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use crate::mission::{inbox_of_two, slack_with, slack_with_a_message};
use crate::native::NativeClient;
use common::TestServer;
use common::frontend::{TestFrontend, Wire, refused};
use serde_json::json;
use switchboard::mux::native::wire::{FromNative, Viewing, What};
use switchboard_protocol::action::{Answer, Asked, Go, Offer, Outcome, Target, names};
use switchboard_protocol::frontend::{Frontend, FrontendMessage, Last, Looking, OnScreen, Wanted};
use switchboard_protocol::input::{Held, Input, KeyCode};
use switchboard_protocol::server::{Change, Reply, ServerMessage};
use switchboard_protocol::state::{
    ColorShade, ColorStep, Holds, InSidebar, Item, Part, PartKind, RoutineOutcome, SettingControl,
    TabColor, UsageSpan, View, ViewHolds,
};
use switchboard_protocol::{ItemId, PaneId, PrId, PromptId, RequestId, TabId, VERSION, ViewId};
use switchboard_ui::describe::Described;

fn wait_until(server: &TestServer, what: &str, done: impl Fn() -> bool) {
    let deadline = common::deadline(Duration::from_secs(15));
    while !done() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}\nserver log: {}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The tabs' and their first panes' ids, in order.
fn tabs_of(server: &TestServer) -> Vec<(TabId, PaneId)> {
    let number = |id: &serde_json::Value| -> u32 { id.as_str().unwrap()[1..].parse().unwrap() };
    let list = server.list();
    let tabs = list["sessions"][0]["tabs"].as_array().unwrap();
    tabs.iter()
        .map(|t| {
            (
                TabId(number(&t["id"])),
                PaneId(number(&t["panes"][0]["id"])),
            )
        })
        .collect()
}

fn new_tab(server: &TestServer, name: &str) -> (TabId, PaneId) {
    let dir = server.dir.path().to_string_lossy().into_owned();
    server.ok(&["new-tab", "-d", "-n", name, "-c", &dir]);
    let tabs = tabs_of(server).into_iter();
    tabs.max_by_key(|(tab, _)| tab.0).unwrap()
}

/// Makes a pane's shell stand in for Claude.
pub(crate) fn stand_in(server: &TestServer, pane: &PaneId) {
    let id = format!("%{}", pane.0);
    let pane_in = |list: &serde_json::Value| {
        let tabs = list["sessions"][0]["tabs"].as_array().unwrap().clone();
        let mut panes = tabs
            .into_iter()
            .flat_map(|t| t["panes"].as_array().unwrap().clone());
        panes.find(|p| p["id"] == id.as_str()).unwrap()
    };
    let pid = pane_in(&server.list())["pid"].as_u64().unwrap();
    let dir = server.home.join(".claude/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let session = json!({"pid": pid, "entrypoint": "cli", "sessionId": format!("s-{pid}")});
    std::fs::write(dir.join(format!("{pid}.json")), session.to_string()).unwrap();
    wait_until(server, "the pane read as Claude's", || {
        pane_in(&server.list())["runs_claude"] == true
    });
}

/// Shows Claude Code's permission prompt in a pane, then echoes what is
/// pressed (see phone.rs).
fn show_prompt(server: &TestServer, pane: &PaneId, question: &str) {
    let pane = format!("%{}", pane.0);
    let shown = format!(
        r#"printf '\033[H\033[2J\033[3J'; printf '\342\224\200\342\224\200\342\224\200\n{question}\n\342\235\257 1. Yes\n  2. No\n\nEsc to cancel\n'; while read -r l; do printf "%s\n" "$l"; done"#
    );
    server.ok(&["send-keys", "-t", &pane, "-l", &shown]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    wait_until(server, "the prompt shown", || {
        let screen = server.ok(&["capture-pane", "-t", &pane]);
        screen.lines().any(|l| l.trim() == "Esc to cancel")
    });
    server.ok(&["set", "-t", &pane, "@agent_state", "waiting"]);
}

fn started() -> TestServer {
    let server = TestServer::start_with_settings(r#"{"phone": true}"#);
    server.attach(100, 30).wait_text("$");
    server
}

/// The prompt a pane shows, as it comes to a frontend following prompts.
fn prompt_told(frontend: &mut TestFrontend, words: &str) -> PromptId {
    frontend.changed("the prompt", |c| match c {
        Change::Prompt { prompt } if prompt.question == words => Some(prompt.id.clone()),
        _ => None,
    })
}

#[test]
fn another_version_is_told_the_servers_and_disconnected() {
    let server = started();
    let mut wire = Wire::open(&server);
    // Its hello is one this version couldn't read.
    let hello = json!({"type": "hello", "version": VERSION + 1, "speaks": "otherwise"});
    wire.say(&hello);
    let until = common::deadline(Duration::from_secs(10));
    let told = wire.next(until);
    assert_eq!(told, Some(ServerMessage::Version { version: VERSION }));
    assert!(wire.has_ended());
}

#[test]
fn tabs_and_prompts_come_whole_then_as_numbered_changes() {
    let server = started();
    let parts = [Part::Tabs, Part::Panes, Part::Prompts];
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &parts);
    let (tab, pane) = tabs_of(&server).remove(0);
    let whole = frontend.wait("the state", |m| match m {
        ServerMessage::State { parts, .. } => Some(parts.clone()),
        _ => None,
    });
    assert_eq!(whole.len(), 3);
    assert!(matches!(&whole[0], Holds::Tabs { tabs, .. } if tabs[0].id == tab));
    assert!(matches!(&whole[1], Holds::Panes { panes } if panes[0].id == pane));

    let (opened, _) = new_tab(&server, "plans");
    frontend.changed("the tab opened", |c| {
        matches!(c, Change::Tab { tab } if tab.id == opened).then_some(())
    });
    let id = format!("@{}", opened.0);
    server.ok(&["rename-tab", "-t", &id, "drafts"]);
    frontend.changed("the tab renamed", |c| {
        matches!(c, Change::Tab { tab } if tab.id == opened && tab.name.contains("drafts"))
            .then_some(())
    });
    server.ok(&["kill-tab", "-t", &id]);
    frontend.changed("the tab closed", |c| {
        matches!(c, Change::TabGone { tab } if *tab == opened).then_some(())
    });

    stand_in(&server, &pane);
    show_prompt(&server, &pane, "Do you want to proceed?");
    let prompt = prompt_told(&mut frontend, "Do you want to proceed?");
    let on = Target::Prompt {
        prompt: prompt.clone(),
    };
    let done = frontend.run(names::ANSWER, on, &[("choice", "2")]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    let shown = format!("%{}", pane.0);
    wait_until(&server, "2 pressed", || {
        let screen = server.ok(&["capture-pane", "-t", &shown]);
        screen.lines().any(|l| l.trim() == "2")
    });
    // The stand-in clears no prompt: another in its place takes it away.
    server.ok(&["send-keys", "-t", &shown, "C-c"]);
    show_prompt(&server, &pane, "And this one?");
    frontend.changed("the prompt gone", |c| {
        matches!(c, Change::PromptGone { prompt: gone } if *gone == prompt).then_some(())
    });
}

#[test]
fn a_tab_comes_with_the_color_a_terminal_draws_and_again_as_the_setting_changes() {
    let server = started();
    let (id, _) = tabs_of(&server).remove(0);
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[Part::Tabs]);
    let first = frontend.state("the tab's color", |p| match p {
        Holds::Tabs { tabs, .. } => Some(tabs[0].color),
        _ => None,
    });
    let first = first.unwrap_or_else(|| {
        frontend.changed("its color", |c| match c {
            Change::Tab { tab } if tab.id == id => tab.color,
            _ => None,
        })
    });
    let shown = |option: &str| {
        let shown = server.ok(&["show", "-t", &format!("@{}", id.0), option]);
        shown.trim().to_string()
    };
    let TabColor::Hue { hue, step, shade } = first else {
        panic!("{first:?}");
    };
    assert_eq!(hue.to_string(), shown("@tab_hue"));
    let is_deep = shown("@tab_step") == "deep";
    assert_eq!(step == ColorStep::Deep, is_deep);
    assert_eq!(shade, ColorShade::Soft);

    let vivid = TabColor::Hue {
        hue,
        step,
        shade: ColorShade::Vivid,
    };
    for (choice, color) in [("vivid", vivid), ("gray", TabColor::Gray)] {
        common::write_settings(&server.home, json!({"phone": true, "tab_colors": choice}));
        frontend.changed(choice, |c| {
            matches!(c, Change::Tab { tab } if tab.id == id && tab.color == Some(color))
                .then_some(())
        });
    }
}

#[test]
fn an_answer_to_a_prompt_no_longer_showing_is_refused() {
    let server = started();
    let (_, pane) = tabs_of(&server).remove(0);
    stand_in(&server, &pane);
    let mut frontend = TestFrontend::connect(&server, Frontend::Phone, &[Part::Prompts]);
    show_prompt(&server, &pane, "Do you want to proceed?");
    let first = prompt_told(&mut frontend, "Do you want to proceed?");
    server.ok(&["send-keys", "-t", &format!("%{}", pane.0), "C-c"]);
    show_prompt(&server, &pane, "And this one?");
    prompt_told(&mut frontend, "And this one?");
    let on = Target::Prompt { prompt: first };
    let why = refused(frontend.run(names::ANSWER, on, &[("choice", "1")]));
    assert!(why.contains("gone"), "{why}");
}

#[test]
fn a_frontend_back_in_a_moment_is_sent_only_what_it_missed() {
    let server = started();
    let parts = [Part::Tabs];
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &parts);
    frontend.state("the tabs", |p| {
        matches!(p, Holds::Tabs { .. }).then_some(())
    });
    let (seen, _) = new_tab(&server, "seen");
    let is_named = |c: &Change, id: &TabId, name: &str| matches!(c, Change::Tab { tab } if tab.id == *id && tab.name.contains(name));
    frontend.changed("the first tab", |c| {
        is_named(c, &seen, "seen").then_some(())
    });
    let last = Last {
        run: frontend.welcome.run.clone(),
        change: frontend.change,
        parts: parts.to_vec(),
    };
    drop(frontend);

    let (missed, _) = new_tab(&server, "missed");
    let again =
        |last: Last| TestFrontend::connect_again(&server, Frontend::Terminal, &parts, Some(last));
    let mut back = again(last.clone());
    assert_eq!(back.welcome.run, last.run);
    back.changed("the tab missed", |c| {
        is_named(c, &missed, "missed").then_some(())
    });
    let is_whole = |m: &ServerMessage| matches!(m, ServerMessage::State { .. });
    assert!(!back.read.iter().any(is_whole), "{:#?}", back.read);
    assert!(back.change > last.change);

    // Another run's numbers say nothing of this one's.
    let mut other = again(Last {
        run: "another".into(),
        ..last
    });
    let tabs = other.state("the tabs whole", |p| match p {
        Holds::Tabs { tabs, .. } => Some(tabs.len()),
        _ => None,
    });
    assert_eq!(tabs, 3);
}

#[test]
fn a_phone_has_only_what_its_commands_allow() {
    let server = started();
    let (shell_tab, shell) = tabs_of(&server).remove(0);
    let (tab, claude) = new_tab(&server, "claude");
    stand_in(&server, &claude);
    let parts = [Part::Tabs, Part::Panes];
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &parts);
    assert!(phone.welcome.claude_panes_only && phone.welcome.listed_places_only);
    assert!(!phone.welcome.parts.contains(&PartKind::Settings));
    let panes = phone.state("the panes", |p| match p {
        Holds::Panes { panes } => Some(panes.clone()),
        _ => None,
    });
    let seen: Vec<&PaneId> = panes.iter().map(|p| &p.id).collect();
    assert_eq!(seen, [&claude]);

    let on = |pane: &PaneId| Target::Pane { pane: pane.clone() };
    let why = refused(phone.run(names::MESSAGE, on(&shell), &[("words", "hello")]));
    assert!(why.contains("Claude"), "{why}");
    let closed = Target::Tab { tab: shell_tab };
    refused(phone.run(names::CLOSE_TAB, closed, &[]));
    refused(phone.run(names::END_PANE, on(&claude), &[]));
    let setting = Target::Setting {
        setting: "phone".into(),
    };
    refused(phone.run(names::SET, setting, &[("value", "true")]));
    refused(phone.run("diff", Target::Tab { tab: tab.clone() }, &[]));

    let elsewhere = server.dir.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let elsewhere = elsewhere.to_string_lossy().into_owned();
    refused(phone.run(names::NEW_CLAUDE, Target::Nothing, &[("place", &elsewhere)]));
    assert_eq!(tabs_of(&server).len(), 2);

    // What its settings turn off is offered neither way.
    let of_settings = [names::PAUSE_AUTOPILOT, names::READ_AGAIN];
    for on in [true, false] {
        common::write_settings(&server.home, json!({ "phone": true, "phone_views": on }));
        let until = common::deadline(Duration::from_secs(10));
        loop {
            let mut again = TestFrontend::connect(&server, Frontend::Phone, &[Part::Actions]);
            let told = again.state("the actions", |p| match p {
                Holds::Actions { actions } => Some(actions.clone()),
                _ => None,
            });
            let told: Vec<String> = told.into_iter().map(|a| a.name).collect();
            let has = |all: &[String]| of_settings.map(|n| all.iter().any(|a| a == n)) == [on; 2];
            if has(&told) && has(&again.welcome.actions) {
                break;
            }
            assert!(Instant::now() < until, "{told:?}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    common::write_settings(&server.home, json!({ "phone": true }));

    // Following one part it isn't sent refuses the lot.
    let shells = Part::Grid {
        pane: shell.clone(),
    };
    for part in [Part::Settings, shells] {
        phone.asked += 1;
        phone.say(FrontendMessage::Follow {
            request: RequestId(phone.asked),
            parts: vec![Part::Tabs, part],
        });
        refused(phone.outcome());
    }

    // Nor is one its hello names sent, beside a Claude's, which is.
    let grids = [&shell, &claude].map(|pane| Part::Grid { pane: pane.clone() });
    let talk = Part::Conversation {
        pane: shell.clone(),
    };
    let parts = [grids.to_vec(), vec![talk]].concat();
    let mut hello = TestFrontend::connect(&server, Frontend::Phone, &parts);
    let screens = hello.wait("the Claude's screen", |m| match m {
        ServerMessage::State { parts, .. } => Some(parts.clone()),
        _ => None,
    });
    let of = |p: &Holds| match p {
        Holds::Grid { grid } => Some(grid.pane.clone()),
        _ => None,
    };
    let screens: Vec<Option<PaneId>> = screens.iter().map(of).collect();
    assert_eq!(screens, [Some(claude.clone())]);
    server.ok(&["send-keys", "-t", &format!("%{}", shell.0), "secret"]);
    std::thread::sleep(Duration::from_millis(1500) * common::patience());
    hello.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    let is_of_the_shell = |m: &ServerMessage| match m {
        ServerMessage::State { parts, .. } => parts.iter().any(|p| match p {
            Holds::Grid { grid } => grid.pane == shell,
            Holds::Conversation { .. } => true,
            _ => false,
        }),
        _ => format!("{m:?}").contains("secret"),
    };
    assert!(!hello.read.iter().any(is_of_the_shell), "{:?}", hello.read);

    // Nor what a pane showed before, one running Claude neither.
    let history = Wanted::History {
        pane: claude.clone(),
        first: 0,
        rows: 10,
    };
    let above = phone.ask(history);
    assert!(matches!(above, Reply::Refused { .. }), "{above:?}");

    // What it types reaches no pane, one running Claude neither.
    let held = Held::default();
    for code in [KeyCode::Char('x'), KeyCode::Char('y')] {
        phone.say(FrontendMessage::Input {
            pane: claude.clone(),
            input: Input::Key { code, held },
        });
    }

    let done = phone.run(names::FLAG, Target::Tab { tab: tab.clone() }, &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    phone.changed("the tab flagged", |c| {
        matches!(c, Change::Tab { tab: t } if t.id == tab && t.flagged).then_some(())
    });
    let again = phone.run(names::FLAG, Target::Tab { tab: tab.clone() }, &[]);
    assert!(matches!(again, Outcome::Refused { .. }), "{again:?}");
    let off = phone.run(names::UNFLAG, Target::Tab { tab: tab.clone() }, &[]);
    assert!(matches!(off, Outcome::Done(_)), "{off:?}");
    let shown = server.ok(&["capture-pane", "-t", &format!("%{}", claude.0)]);
    assert!(!shown.contains('x') && !shown.contains('y'), "{shown}");
}

/// A pane's screen stops with the Claude in it, and with the setting that
/// lets the phone see it, though it was followed before.
#[test]
fn a_phone_is_sent_a_panes_screen_only_while_it_may_see_it() {
    let server = started();
    let (_, pane) = new_tab(&server, "claude");
    stand_in(&server, &pane);
    let id = format!("%{}", pane.0);
    let parts = [Part::Grid { pane: pane.clone() }];
    let draws = |m: &ServerMessage| match m {
        ServerMessage::State { parts, .. } => parts.iter().any(|p| matches!(p, Holds::Grid { .. })),
        ServerMessage::Changed { to, .. } => {
            matches!(**to, Change::Grid { .. } | Change::Whole { .. })
        }
        _ => false,
    };
    let say = |words: &str| {
        server.ok(&["send-keys", "-t", &id, "-l", words]);
        wait_until(&server, words, || {
            server.ok(&["capture-pane", "-t", &id]).contains(words)
        });
    };
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &parts);
    phone.state("the screen", |p| {
        matches!(p, Holds::Grid { .. }).then_some(())
    });
    say("alpha");
    phone.wait("what is typed", |m| draws(m).then_some(()));

    let screens = |on: bool| {
        common::write_settings(&server.home, json!({ "phone": true, "phone_screen": on }));
    };
    // Whether the server lets it follow the screen, asked in its order.
    let is_refused = |phone: &mut TestFrontend| {
        phone.asked += 1;
        let asked = RequestId(phone.asked);
        phone.say(FrontendMessage::Follow {
            request: asked.clone(),
            parts: parts.to_vec(),
        });
        phone.ask(Wanted::Offers {
            on: Target::Nothing,
        });
        let is_it = |m: &ServerMessage| matches!(m, ServerMessage::Outcome { request, .. } if *request == asked);
        phone.read.iter().any(is_it)
    };
    let until = common::deadline(Duration::from_secs(10));
    screens(false);
    while !is_refused(&mut phone) {
        assert!(Instant::now() < until, "the setting was never read");
    }
    phone.read.clear();
    say("bravo");
    std::thread::sleep(Duration::from_millis(500) * common::patience());
    is_refused(&mut phone);
    assert!(!phone.read.iter().any(draws));

    // Back on, the screen comes whole.
    screens(true);
    phone.state("the screen again", |p| {
        matches!(p, Holds::Grid { .. }).then_some(())
    });

    let sessions = server.home.join(".claude/sessions");
    std::fs::remove_dir_all(&sessions).unwrap();
    // At once, whatever the sidebar last read.
    assert!(is_refused(&mut phone));
    phone.read.clear();
    say("delta");
    std::thread::sleep(Duration::from_millis(500) * common::patience());
    is_refused(&mut phone);
    assert!(!phone.read.iter().any(draws));
}

/// With the phone app off, nothing is there for a phone.
#[test]
fn a_phone_is_refused_everything_while_the_phone_app_is_off() {
    let server = TestServer::start();
    server.attach(100, 30).wait_text("$");
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &[Part::Tabs]);
    let tab = tabs_of(&server).remove(0).0;
    let why = refused(phone.run(names::MARK_SEEN, Target::Tab { tab }, &[]));
    assert!(why.contains("phone app is off"), "{why}");
    let offers = phone.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    assert!(matches!(offers, Reply::Refused { .. }), "{offers:?}");
    let is_state = |m: &ServerMessage| matches!(m, ServerMessage::State { .. });
    assert!(!phone.read.iter().any(is_state), "{:#?}", phone.read);
}

#[test]
fn a_frontends_own_action_is_refused_by_name() {
    let server = started();
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &[]);
    let why = refused(frontend.run("next-tab", Target::Nothing, &[]));
    assert!(why.contains("frontend's own"), "{why}");
    assert!(!frontend.welcome.actions.iter().any(|a| a == "next-tab"));
    // Nor is one that acts on what a terminal has in front.
    refused(frontend.run("toggle-theme", Target::Nothing, &[]));
    assert!(!frontend.welcome.actions.iter().any(|a| a == "toggle-theme"));
    refused(frontend.run("no-such-action", Target::Nothing, &[]));
}

#[test]
fn closing_a_tab_whose_program_is_on_another_screen_asks_first() {
    let server = started();
    let (tab, pane) = new_tab(&server, "build");
    let shown = format!("%{}", pane.0);
    server.ok(&["send-keys", "-t", &shown, "-l", "sleep 600"]);
    server.ok(&["send-keys", "-t", &shown, "Enter"]);
    let mut asking = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let on = Target::Tab { tab: tab.clone() };
    let mut other = TestFrontend::connect(&server, Frontend::Terminal, &[]);
    other.looks(&tab, &[(&pane, 80, 20)]);

    let offers = |frontend: &mut TestFrontend| match frontend.ask(Wanted::Offers { on: on.clone() })
    {
        Reply::Offers { offers } => offers,
        other => panic!("{other:?}"),
    };
    let until = common::deadline(Duration::from_secs(10));
    loop {
        let close = offers(&mut asking);
        let close = close.iter().find(|o| o.action == names::CLOSE_TAB).unwrap();
        assert!(close.allowed);
        if close.asks {
            break;
        }
        assert!(Instant::now() < until, "the program never ran");
        std::thread::sleep(Duration::from_millis(50));
    }

    let ask = |asking: &mut TestFrontend| match asking.run(names::CLOSE_TAB, on.clone(), &[]) {
        Outcome::Asks { question } => question,
        other => panic!("{other:?}"),
    };
    let question = ask(&mut asking);
    assert_eq!(question.about, on);
    assert!(question.list[0].contains("sleep 600"), "{question:?}");
    assert!(question.list[0].contains("build"), "{question:?}");
    assert!(matches!(question.takes, Asked::Choices { .. }));
    assert_eq!(
        (question.yes.as_deref(), question.ends),
        (Some("yes"), true)
    );

    let answers = |asking: &mut TestFrontend, question, answer| {
        asking.asked += 1;
        asking.say(FrontendMessage::Answer {
            request: RequestId(asking.asked),
            question,
            answer,
        });
        asking.outcome()
    };
    let is_open = || tabs_of(&server).iter().any(|(t, _)| *t == tab);
    let left = answers(&mut asking, question.id, Answer::Closed);
    assert!(matches!(left, Outcome::Done(_)), "{left:?}");
    assert!(is_open(), "closed with no yes");
    // Closed elsewhere while it is asked, it is taken down.
    let (other_tab, other_pane) = new_tab(&server, "other");
    let other_shown = format!("%{}", other_pane.0);
    server.ok(&["send-keys", "-t", &other_shown, "-l", "sleep 600"]);
    server.ok(&["send-keys", "-t", &other_shown, "Enter"]);
    other.looks(&other_tab, &[(&other_pane, 80, 20)]);
    other.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    let on_other = Target::Tab { tab: other_tab };
    let until = common::deadline(Duration::from_secs(10));
    let asks = |asking: &mut TestFrontend| match asking.ask(Wanted::Offers {
        on: on_other.clone(),
    }) {
        Reply::Offers { offers } => offers.iter().any(|o| o.asks),
        other => panic!("{other:?}"),
    };
    while !asks(&mut asking) {
        assert!(Instant::now() < until, "the program never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    let Outcome::Asks { question: gone } = asking.run(names::CLOSE_TAB, on_other.clone(), &[])
    else {
        panic!("it closed with no question");
    };
    server.ok(&["kill-pane", "-t", &other_shown]);
    asking.wait("the question gone", |m| {
        matches!(m, ServerMessage::QuestionGone { question } if *question == gone.id).then_some(())
    });
    other.looks(&tab, &[(&pane, 80, 20)]);
    other.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    let question = ask(&mut asking);
    let yes = Answer::Choice {
        value: "yes".into(),
    };
    asking.asked += 1;
    asking.say(FrontendMessage::Answer {
        request: RequestId(asking.asked),
        question: question.id,
        answer: yes,
    });
    let done = asking.outcome();
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    wait_until(&server, "the tab closed", || !is_open());
}

#[test]
fn the_app_is_asked_about_what_a_zoomed_tab_hides() {
    let server = TestServer::start();
    let mut terminal = server.attach(100, 30);
    terminal.wait_text("$");
    let (tab, pane) = tabs_of(&server).remove(0);
    let shown = format!("%{}", pane.0);
    server.ok(&["send-keys", "-t", &shown, "-l", "sleep 600"]);
    server.ok(&["send-keys", "-t", &shown, "Enter"]);
    server.ok(&["press", "split-right"]);
    server.ok(&["press", "zoom"]);
    wait_until(&server, "the new pane zoomed", || {
        let tab = server.list()["sessions"][0]["tabs"][0].clone();
        tab["zoomed"] == true && tab["panes"].as_array().unwrap().len() == 2
    });
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let on = Target::Tab { tab: tab.clone() };
    let until = common::deadline(Duration::from_secs(10));
    let is_asked = |app: &mut TestFrontend| match app.ask(Wanted::Offers { on: on.clone() }) {
        Reply::Offers { offers } => offers.iter().any(|o| o.asks),
        other => panic!("{other:?}"),
    };
    while !is_asked(&mut app) {
        assert!(Instant::now() < until, "the program never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    let Outcome::Asks { question } = app.run(names::CLOSE_TAB, on.clone(), &[]) else {
        panic!("it closed with no question");
    };
    assert!(question.list[0].contains("sleep 600"), "{question:?}");
}

#[test]
fn the_app_ends_a_pane_unasked_with_asking_before_closing_one_off() {
    for asks in [true, false] {
        let settings = format!(r#"{{ "confirm_close": {asks} }}"#);
        let server = TestServer::start_with_settings(&settings);
        server.attach(100, 30).wait_text("$");
        let (_, pane) = new_tab(&server, "build");
        let shown = format!("%{}", pane.0);
        server.ok(&["send-keys", "-t", &shown, "-l", "sleep 600"]);
        server.ok(&["send-keys", "-t", &shown, "Enter"]);
        wait_until(&server, "the program", || {
            server.list().to_string().contains("sleep")
        });
        let mut app = TestFrontend::connect(&server, Frontend::Mac, &[]);
        let came = app.run(names::END_PANE, Target::Pane { pane }, &[]);
        assert_eq!(matches!(came, Outcome::Asks { .. }), asks, "{came:?}");
    }
}

#[test]
fn the_app_closing_a_tab_in_an_unlanded_worktree_can_remove_it_too() {
    let server = started();
    let (repo, tree) = crate::worktree_sweep::unlanded_worktree(&server);
    server.ok(&["new-tab", "-d", "-n", "work", "-c", tree.to_str().unwrap()]);
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let opened = tabs_of(&server).pop().unwrap().0;
    let on = Target::Tab {
        tab: opened.clone(),
    };
    let Outcome::Asks { question } = app.run(names::CLOSE_TAB, on, &[]) else {
        panic!("it closed with no question");
    };
    assert!(!question.ends, "{question:?}");
    let has = |line: &str| question.list.iter().any(|l| l.contains(line));
    assert!(has("Removing it loses 1 untracked file"), "{question:?}");
    assert!(has("Its branch keeps 1 commit"), "{question:?}");
    app.asked += 1;
    app.say(FrontendMessage::Answer {
        request: RequestId(app.asked),
        question: question.id,
        answer: Answer::Choice {
            value: "remove".into(),
        },
    });
    let done = app.outcome();
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    wait_until(&server, "the tab closed", || {
        tabs_of(&server).iter().all(|(tab, _)| *tab != opened)
    });
    wait_until(&server, "the worktree removed", || !tree.exists());
    assert!(repo.exists());
}

#[test]
fn a_tab_in_front_of_a_focused_frontend_is_seen() {
    let server = started();
    let (tab, pane) = new_tab(&server, "claude");
    stand_in(&server, &pane);
    let shown = format!("%{}", pane.0);
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &[Part::Tabs]);
    // The app's own window says whether its tab is looked at.
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[]);
    app.looks(&tab, &[]);
    app.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    server.ok(&["set", "-t", &shown, "@agent_state", "done"]);
    frontend.changed("the tab unseen", |c| {
        matches!(c, Change::Tab { tab: t } if t.id == tab && !t.seen).then_some(())
    });
    frontend.looks(&tab, &[(&pane, 80, 20)]);
    frontend.changed("the tab seen", |c| {
        matches!(c, Change::Tab { tab: t } if t.id == tab && t.seen).then_some(())
    });
}

#[test]
fn a_pane_takes_the_keys_and_the_size_of_the_frontend_used_last() {
    let server = TestServer::start();
    let mut terminal = server.attach(100, 30);
    terminal.wait_text("$");
    let (tab, pane) = tabs_of(&server).remove(0);
    let parts = [Part::Grid { pane: pane.clone() }];
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &parts);
    let size = |server: &TestServer| {
        let pane = &server.list()["sessions"][0]["tabs"][0]["panes"][0];
        (
            pane["cols"].as_u64().unwrap(),
            pane["rows"].as_u64().unwrap(),
        )
    };
    let own = size(&server);
    // Only connected, it takes no size from the terminal in use.
    frontend.say(FrontendMessage::Looking(Looking {
        tab: Some(tab.clone()),
        panes: vec![OnScreen {
            pane: pane.clone(),
            cols: 41,
            rows: 12,
        }],
        focused: false,
    }));
    frontend.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    assert_eq!(size(&server), own);
    frontend.looks(&tab, &[(&pane, 41, 12)]);
    wait_until(&server, "the frontend's size", || size(&server) == (41, 12));

    let held = Held::default();
    let mut key = |code| {
        frontend.say(FrontendMessage::Input {
            pane: pane.clone(),
            input: Input::Key { code, held },
        });
    };
    "echo from-a-frontend"
        .chars()
        .for_each(|c| key(KeyCode::Char(c)));
    key(KeyCode::Enter);
    wait_until(&server, "what was typed run", || {
        let screen = server.ok(&["capture-pane", "-t", &format!("%{}", pane.0)]);
        screen.lines().any(|l| l.trim() == "from-a-frontend")
    });
    frontend.changed("the pane's screen", |c| {
        matches!(c, Change::Grid { .. } | Change::Whole { .. }).then_some(())
    });

    terminal.type_text("x");
    wait_until(&server, "the terminal's size", || size(&server) == own);
}

#[test]
fn a_claude_starts_in_any_directory_for_a_frontend_on_the_computer() {
    let server = started();
    let place = server.dir.path().join("work");
    std::fs::create_dir_all(&place).unwrap();
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let place = place.to_string_lossy().into_owned();
    // The directory of the tab in front of it is offered first.
    server.ok(&["new-tab", "-d", "-n", "work", "-c", &place]);
    let front = tabs_of(&server).pop().unwrap().0;
    frontend.looks(&front, &[]);
    let until = common::deadline(Duration::from_secs(10));
    loop {
        let offers = frontend.ask(Wanted::Offers {
            on: Target::Nothing,
        });
        let Reply::Offers { offers } = offers else {
            panic!("{offers:?}");
        };
        let new = offers.iter().find(|o| o.action == names::NEW_CLAUDE);
        let first = new.and_then(|o| o.choices["place"].first()).cloned();
        if first.as_ref().is_some_and(|c| c.value.ends_with("/work")) {
            break;
        }
        assert!(Instant::now() < until, "{first:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Offered once, not of the tab as well, as a phone is.
    let tab = Target::Tab { tab: front.clone() };
    let offers = frontend.ask(Wanted::Offers { on: tab });
    let Reply::Offers { offers } = offers else {
        panic!("{offers:?}");
    };
    assert!(offers.iter().all(|o| o.action != names::NEW_CLAUDE));
    let done = frontend.run(names::NEW_CLAUDE, Target::Nothing, &[("place", &place)]);
    let Outcome::Done(done) = done else {
        panic!("{done:?}");
    };
    let tabs = tabs_of(&server).into_iter();
    let tab = tabs.map(|(tab, _)| tab).max().unwrap();
    assert_eq!(done.go, Some(Go::Tab { tab }));
}

#[test]
fn closing_every_merged_tab_says_why_it_cant_with_none_merged() {
    let server = started();
    let mut mac = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let offers = mac.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    let Reply::Offers { offers } = offers else {
        panic!("{offers:?}");
    };
    let close = offers.iter().find(|o| o.action == names::CLOSE_MERGED_TABS);
    let why = "No tab is merged.".to_string();
    assert_eq!(close.unwrap().why_not.as_ref(), Some(&why));
    let refused = mac.run(names::CLOSE_MERGED_TABS, Target::Nothing, &[]);
    assert_eq!(refused, Outcome::Refused { why });
}

#[cfg(feature = "phone")]
#[test]
fn a_phone_is_paired_by_the_frontend_used_last_on_the_computer() {
    let server = started();
    let mut mac = TestFrontend::connect(&server, Frontend::Mac, &[Part::Jobs]);
    let tab = tabs_of(&server).remove(0).0;
    mac.looks(&tab, &[]);
    // Answered once the server has taken what was said before it.
    mac.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &[Part::Jobs]);
    let started = phone.run(names::PAIR_PHONE, Target::Nothing, &[("device", "iPhone")]);
    let Outcome::Started { job } = started else {
        panic!("{started:?}");
    };
    let question = mac.wait("the question", |m| match m {
        ServerMessage::Question { question } => Some(question.clone()),
        _ => None,
    });
    assert_eq!(question.takes, Asked::Words);
    assert_eq!((question.yes, question.ends), (None, false));
    assert!(question.words.contains("iPhone"));
    mac.asked += 1;
    mac.say(FrontendMessage::Answer {
        request: RequestId(mac.asked),
        question: question.id,
        answer: Answer::Closed,
    });
    mac.outcome();
    phone.changed("the job's end", |c| {
        matches!(c, Change::Job { job: j } if j.id == job && j.end.is_some()).then_some(())
    });
    let is_asked = |m: &ServerMessage| matches!(m, ServerMessage::Question { .. });
    assert!(!phone.read.iter().any(is_asked));
}

/// The numbers go on across an upgrade, as the connections do.
#[test]
fn an_upgrade_keeps_the_frontends_connected_and_what_they_missed() {
    let server = started();
    let parts = [Part::Tabs];
    let whole = |p: &Holds| matches!(p, Holds::Tabs { .. }).then_some(());
    let mut left = TestFrontend::connect(&server, Frontend::Mac, &parts);
    left.state("the tabs", whole);
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &parts);
    frontend.state("the tabs", whole);
    let (kept, pane) = new_tab(&server, "kept");
    let is_named = |c: &Change, id: &TabId, name: &str| matches!(c, Change::Tab { tab } if tab.id == *id && tab.name.contains(name));
    let told = |c: &Change| is_named(c, &kept, "kept").then_some(());
    left.changed("the tab", told);
    frontend.changed("the tab", told);
    // A phone's followed screen, held to its pane's Claude in the new build
    // too, goes on as it was.
    let (_, claude) = new_tab(&server, "claude");
    stand_in(&server, &claude);
    let screens = [Part::Grid {
        pane: claude.clone(),
    }];
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &screens);
    phone.state("the screen", |p| {
        matches!(p, Holds::Grid { .. }).then_some(())
    });
    let last = Last {
        run: left.welcome.run.clone(),
        change: left.change,
        parts: parts.to_vec(),
    };
    drop(left);

    // A question open as the server restarts is taken down.
    let id = format!("%{}", pane.0);
    server.ok(&["send-keys", "-t", &id, "-l", "sleep 600"]);
    server.ok(&["send-keys", "-t", &id, "Enter"]);
    let mut other = TestFrontend::connect(&server, Frontend::Terminal, &[]);
    other.looks(&kept, &[(&pane, 80, 20)]);
    let on = Target::Tab { tab: kept.clone() };
    let until = common::deadline(Duration::from_secs(10));
    let question = loop {
        let offers = frontend.ask(Wanted::Offers { on: on.clone() });
        let Reply::Offers { offers } = offers else {
            panic!("{offers:?}");
        };
        if offers
            .iter()
            .any(|o| o.action == names::CLOSE_TAB && o.asks)
        {
            break match frontend.run(names::CLOSE_TAB, on, &[]) {
                Outcome::Asks { question } => question.id,
                other => panic!("{other:?}"),
            };
        }
        assert!(Instant::now() < until, "the program never ran");
        std::thread::sleep(Duration::from_millis(50));
    };

    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    frontend.wait("the question gone", |m| {
        matches!(m, ServerMessage::QuestionGone { question: q } if *q == question).then_some(())
    });
    let (after, _) = new_tab(&server, "after");
    let told = |c: &Change| is_named(c, &after, "after").then_some(());
    frontend.changed("the tab opened in the new build", told);
    let is_state = |m: &ServerMessage| matches!(m, ServerMessage::State { .. });
    assert!(!frontend.read.iter().any(is_state), "{:#?}", frontend.read);
    let flagged = frontend.run(names::FLAG, Target::Tab { tab: after.clone() }, &[]);
    assert!(matches!(flagged, Outcome::Done(_)), "{flagged:?}");

    let typed = format!("%{}", claude.0);
    server.ok(&["send-keys", "-t", &typed, "-l", "x"]);
    phone.changed("its screen", |c| {
        matches!(c, Change::Grid { .. }).then_some(())
    });
    assert!(!phone.read.iter().any(is_state), "{:#?}", phone.read);

    let mut back = TestFrontend::connect_again(&server, Frontend::Mac, &parts, Some(last.clone()));
    assert_eq!(back.welcome.run, last.run);
    back.changed("the tab missed", told);
    assert!(!back.read.iter().any(is_state), "{:#?}", back.read);
    assert!(back.change > last.change);
}

/// A build of another version of the protocol, stood in for by one whose
/// handover says it was written in another.
#[test]
fn an_upgrade_to_another_version_of_the_protocol_says_so_and_ends_the_connection() {
    use std::os::unix::fs::PermissionsExt;
    let (server, bin) = TestServer::start_from_copy();
    server.attach(100, 30).wait_text("$");
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &[Part::Tabs]);
    frontend.state("the tabs", |p| {
        matches!(p, Holds::Tabs { .. }).then_some(())
    });
    let last = Last {
        run: frontend.welcome.run.clone(),
        change: frontend.change,
        parts: vec![Part::Tabs],
    };
    let real = bin.with_file_name("switchboard-real");
    std::fs::rename(&bin, &real).unwrap();
    let real = real.to_string_lossy().into_owned();
    let older = format!(
        r#"#!/bin/sh
if [ "$2" = --handover ]; then
  sed 's/"protocol":{VERSION},/"protocol":999,/g' "$3" > "$3.other" && mv "$3.other" "$3"
fi
exec "{real}" "$@"
"#
    );
    std::fs::write(&bin, older).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    frontend.wait("the version", |m| {
        matches!(m, ServerMessage::Version { version: VERSION }).then_some(())
    });
    assert!(frontend.wire.has_ended());
    // Nothing of what it was sent is kept for it.
    let parts = [Part::Tabs];
    let mut back = TestFrontend::connect_again(&server, Frontend::Terminal, &parts, Some(last));
    back.state("the tabs whole", |p| {
        matches!(p, Holds::Tabs { .. }).then_some(())
    });
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let run = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output();
    assert!(run.unwrap().status.success(), "git {args:?}");
}

#[test]
fn taking_a_pr_out_of_the_merge_queue_asks_first() {
    let server = started();
    let repo = server.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    let queue = repo.join(".git/pr.queue");
    let prs = json!([{ "number": 41, "path": repo }, { "number": 42, "path": repo }]);
    std::fs::write(&queue, json!({ "prs": prs }).to_string()).unwrap();
    server.ok(&["new-tab", "-d", "-c", &repo.to_string_lossy()]);

    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &[Part::Views]);
    let leaves = "leave-merge-queue";
    assert!(frontend.welcome.options.iter().any(|o| o == leaves));
    let landing = |views: &[switchboard_protocol::state::View]| {
        let view = views.iter().find(|v| v.id.0 == "landing")?;
        let mut items = view.groups.iter().flat_map(|g| &g.items);
        let item = items.find(|i| i.id.0.contains("41"))?;
        let offer = item.offers.iter().find(|o| o.action == leaves)?;
        assert!(offer.asks && offer.allowed, "{offer:?}");
        Some((view.id.clone(), item.id.clone()))
    };
    let (view, item): (ViewId, ItemId) = frontend.wait("the PR landing", |m| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
            Holds::Views { views } => landing(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::View { view } => landing(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    });
    let queued = || {
        let read = std::fs::read_to_string(&queue).unwrap();
        let read: serde_json::Value = serde_json::from_str(&read).unwrap();
        let prs = read["prs"].as_array().unwrap().iter();
        prs.map(|p| p["number"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    let on = Target::Item { view, item };
    let asked = frontend.run(leaves, on, &[]);
    let Outcome::Asks { question } = asked else {
        panic!("{asked:?}");
    };
    assert!(question.words.contains("#41"), "{question:?}");
    assert_eq!(queued(), [41, 42]);
    frontend.asked += 1;
    frontend.say(FrontendMessage::Answer {
        request: RequestId(frontend.asked),
        question: question.id,
        answer: Answer::Choice {
            value: "yes".into(),
        },
    });
    let done = frontend.outcome();
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    assert_eq!(queued(), [42]);
}

#[test]
fn a_landing_pr_of_no_tab_is_among_the_apps_prs_and_its_view_holds_its_train() {
    let server = started();
    let repo = server.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    let origin = "https://github.com/acme/widgets.git";
    git(&repo, &["remote", "add", "origin", origin]);
    // Nothing a fetch of it runs leaves the test.
    git(
        &repo,
        &["config", "url./nowhere/.insteadOf", "https://github.com/"],
    );
    let checks = json!({ "passed": 1, "failed": 0, "running": 2 });
    let train = json!({ "branch": "ci/train-3", "prs": [{ "number": 41, "head": "h" }], "since": 5, "checks": checks });
    let queue = json!({ "prs": [{ "number": 41, "path": "/elsewhere" }], "train": train });
    std::fs::write(repo.join(".git/pr.queue"), queue.to_string()).unwrap();
    server.ok(&["new-tab", "-d", "-c", &repo.to_string_lossy()]);

    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views, Part::Prs]);
    let (listed, held) = (Cell::new(false), RefCell::new(None));
    let of_views = |views: &[View]| {
        let landing = views.iter().find(|v| v.id.0 == "landing");
        if let Some(ViewHolds::Landing { repositories }) = landing.and_then(|v| v.holds.as_ref()) {
            let train = repositories.first().and_then(|r| r.trains.first());
            held.replace(train.cloned());
        }
    };
    let is_it = |id: &PrId| id.0 == "acme/widgets#41";
    let of_part = |part: &Holds| match part {
        Holds::Prs { prs } => listed.set(prs.iter().any(|p| is_it(&p.id))),
        Holds::Views { views } => of_views(views),
        _ => {}
    };
    let train = frontend.wait("the PR landing, with its train", |m| {
        match m {
            ServerMessage::State { parts, .. } => parts.iter().for_each(of_part),
            ServerMessage::Changed { to, .. } => match &**to {
                Change::Whole { part } => of_part(part),
                Change::Pr { pr } if is_it(&pr.id) => listed.set(true),
                Change::View { view } => of_views(std::slice::from_ref(view)),
                _ => {}
            },
            _ => {}
        }
        held.borrow().clone().filter(|_| listed.get())
    });
    let counted = train.checks.unwrap();
    assert_eq!(
        (train.name.as_str(), counted.passed, counted.running),
        ("Train 3", 1, 2)
    );
    assert_eq!(train.items[0].waits_on, "Its train's CI");
}

#[test]
fn the_apps_resources_have_a_tabs_processes_and_more_of_one_asked_for() {
    let server = started();
    server.ok(&["send-keys", "sleep 4321", "Enter"]);
    wait_until(&server, "the process", || {
        let shell = server.list()["sessions"][0]["tabs"][0]["panes"][0]["pid"].as_u64();
        let started = shell.map(|pid| switchboard::mux::procinfo::children_of(pid as u32));
        started.is_some_and(|pids| !pids.is_empty())
    });
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let of_views = |views: &[View]| {
        let view = views.iter().find(|v| v.id.0 == "resources")?;
        let mut told = view.groups.iter().flat_map(|g| &g.items);
        let uses = told.find_map(|item| item.resources.clone())?;
        let has_computer = matches!(
            &view.holds,
            Some(ViewHolds::Resources { computer: Some(c), .. }) if c.cores > 0
        );
        let mut processes = uses.processes.into_iter();
        let its = processes.find(|p| p.command == "sleep 4321")?;
        has_computer.then_some(its)
    };
    let process = frontend.wait("the tab's process", |m| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|part| match part {
            Holds::Views { views } => of_views(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::Whole {
                part: Holds::Views { views },
            } => of_views(views),
            Change::View { view } => of_views(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    });
    let Reply::Process { process: more } = frontend.ask(Wanted::Process { pid: process.pid })
    else {
        panic!("more of the process");
    };
    assert!(more.started.is_some() && more.directory.is_some());
    assert!(more.parent.is_some());
    assert!(!more.history.cpu.is_empty());

    // One under no tab isn't told, nor any to the phone.
    let own = frontend.ask(Wanted::Process {
        pid: std::process::id(),
    });
    assert!(matches!(own, Reply::Refused { .. }), "{own:?}");
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &[]);
    let told = phone.ask(Wanted::Process { pid: process.pid });
    assert!(matches!(told, Reply::Refused { .. }), "{told:?}");
}

#[test]
fn a_setting_takes_no_folder_that_isnt_there() {
    let server = started();
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let mut set = |value: &str| {
        let on = Target::Setting {
            setting: "new_tab_home".into(),
        };
        frontend.run(names::SET, on, &[("value", value)])
    };
    let here = server.dir.path().to_string_lossy().into_owned();
    assert!(matches!(set(&here), Outcome::Done(_)));
    let why = refused(set(&format!("{here}/nowhere")));
    assert!(why.contains("isn't a folder"), "{why}");
    assert!(matches!(set(""), Outcome::Done(_)));
}

#[test]
fn a_picture_sent_reaches_a_claude_with_the_message_that_names_it() {
    let server = started();
    let (_, pane) = tabs_of(&server).remove(0);
    stand_in(&server, &pane);
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &[]);
    let png = [&b"\x89PNG\r\n\x1a\n"[..], &[0; 32]].concat();
    frontend.asked += 1;
    let request = RequestId(frontend.asked);
    frontend.say(FrontendMessage::Picture {
        request: request.clone(),
        name: "shot.png".into(),
        data: switchboard::util::base64(&png),
    });
    let picture = frontend.wait("the picture kept", |m| match m {
        ServerMessage::Reply { request: of, reply } if *of == request => match reply {
            Reply::Kept { picture } => Some(picture.clone()),
            other => panic!("{other:?}"),
        },
        _ => None,
    });
    let file = server.state.join("phone/images").join(&picture.0);
    assert_eq!(std::fs::read(&file).unwrap(), png);
    let on = Target::Pane { pane: pane.clone() };
    let given = [("words", "look at this"), ("pictures", picture.0.as_str())];
    let sent = frontend.run(names::MESSAGE, on, &given);
    assert!(matches!(sent, Outcome::Done(_)), "{sent:?}");
    let shown = format!("%{}", pane.0);
    wait_until(&server, "the message with the picture's path", || {
        let screen = server.ok(&["capture-pane", "-t", &shown]);
        let screen: String = screen.split_whitespace().collect();
        screen.contains("lookatthis") && screen.contains(&picture.0)
    });
}

#[test]
fn a_pr_read_whole_is_the_one_the_pr_view_shows() {
    let server = started();
    let (_, pane) = tabs_of(&server).remove(0);
    let cache = server.home.join(".cache/switchboard/pr-view");
    std::fs::create_dir_all(&cache).unwrap();
    let check = |name: &str, conclusion: &str| json!({ "__typename": "CheckRun", "name": name, "status": "COMPLETED", "conclusion": conclusion });
    // The copy M-v last read, which it opens on.
    let read = json!({
        "number": 41, "title": "Time the redraw", "url": "https://github.com/acme/notes/pull/41",
        "state": "OPEN", "body": "Both fixture sets.",
        "last": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": [
            check("Clippy", "FAILURE"), check("Formatting", "SUCCESS"),
        ] } } } }] },
    });
    std::fs::write(cache.join("acme%notes#41.json"), read.to_string()).unwrap();
    let shown = format!("%{}", pane.0);
    server.ok(&["set", "-t", &shown, "@tab_prs", "acme/notes#41"]);
    server.ok(&["set", "-t", &shown, "@tab_prs_made", "acme/notes#41"]);

    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &[]);
    let id = PrId("acme/notes#41".into());
    let until = common::deadline(Duration::from_secs(10));
    let pr = loop {
        match frontend.ask(Wanted::Pr { pr: id.clone() }) {
            Reply::Pr { pr } => break pr,
            other => assert!(Instant::now() < until, "{other:?}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(pr.pr.title, "Time the redraw");
    assert_eq!(pr.text.as_deref(), Some("Both fixture sets."));
    let mut checks: Vec<_> = pr
        .checks
        .iter()
        .map(|c| (c.name.as_str(), c.state))
        .collect();
    checks.sort_by_key(|(name, _)| *name);
    use switchboard_protocol::state::CheckState;
    assert_eq!(
        checks,
        [
            ("Clippy", CheckState::Failed),
            ("Formatting", CheckState::Passed)
        ]
    );
    assert_eq!((pr.pr.checks.failed, pr.pr.checks.passed), (1, 1));

    // Read again only while its service is on, as the offer says.
    let on = Target::Pr { pr: id };
    common::write_settings(&server.home, json!({ "phone": true, "github": false }));
    let until = common::deadline(Duration::from_secs(10));
    loop {
        let ran = frontend.run(names::READ_AGAIN, on.clone(), &[]);
        if matches!(ran, Outcome::Refused { .. }) {
            break;
        }
        assert!(Instant::now() < until, "{ran:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Claude Code's hook for `pane`'s Claude, as `switchboard hook` sends it.
fn hook(server: &TestServer, pane: &str, input: &serde_json::Value) {
    let event = input["hook_event_name"].as_str().unwrap().to_string();
    let msg = switchboard::mux::proto::ClientMsg::Command {
        args: vec!["hook".into(), event],
        cwd: server.dir.path().to_path_buf(),
        pane: Some(pane.to_string()),
        stdin: Some(input.to_string().into_bytes()),
        by_hand: false,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = switchboard::mux::socket::run_command_at(&server.socket(), &msg, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
}

/// A ticket's line in the list follows the copy it was read from, each time
/// that is read again.
#[test]
fn a_tickets_line_follows_what_is_read_of_it() {
    use switchboard_protocol::state::TicketState;
    let server = started();
    let (_, pane) = tabs_of(&server).remove(0);
    let issues = server
        .home
        .join(".cache/switchboard/ticket-view/issues/acme/notes");
    std::fs::create_dir_all(&issues).unwrap();
    let write = |state: &str| {
        let issue = json!({ "number": 163, "title": "Time it", "body": "Today.", "state": state });
        std::fs::write(issues.join("163.json"), issue.to_string()).unwrap();
    };
    write("open");
    let shown = format!("%{}", pane.0);
    server.ok(&["set", "-t", &shown, "@tab_ticket", "acme/notes#163"]);
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[Part::Tickets]);
    let until = common::deadline(Duration::from_secs(10));
    let ticket = switchboard_protocol::TicketId("acme/notes#163".into());
    loop {
        match frontend.ask(Wanted::Ticket {
            ticket: ticket.clone(),
        }) {
            Reply::Ticket { ticket } => {
                assert_eq!(ticket.ticket.state, Some(TicketState::Open));
                break;
            }
            other => assert!(Instant::now() < until, "{other:?}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(20));
    write("closed");
    server.ok(&["set", "-t", &shown, "@mine", "again"]);
    frontend.changed("the ticket done", |c| {
        matches!(c, Change::Ticket { ticket: t } if t.id == ticket && t.state == Some(TicketState::Done))
            .then_some(())
    });

    // One with no description has been read all the same.
    let issue = json!({ "number": 163, "title": "Time it", "body": null, "state": "closed" });
    std::fs::write(issues.join("163.json"), issue.to_string()).unwrap();
    match frontend.ask(Wanted::Ticket {
        ticket: ticket.clone(),
    }) {
        Reply::Ticket { ticket } => assert_eq!(ticket.text.as_deref(), Some("")),
        other => panic!("{other:?}"),
    }

    // Its line goes on in a new build, where nothing has read it.
    frontend.read.clear();
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    std::thread::sleep(Duration::from_secs(12) * common::patience());
    frontend.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    let is_blank = |m: &ServerMessage| match m {
        ServerMessage::Changed { to, .. } => {
            matches!(&**to, Change::Ticket { ticket: t } if t.title.is_empty() || t.state.is_none())
        }
        _ => false,
    };
    assert!(!frontend.read.iter().any(is_blank), "{:#?}", frontend.read);
}

/// A reminder come due in the tab in front is done with once the frontend is
/// used there.
#[test]
fn a_reminder_due_in_front_is_done_with_by_typing_there() {
    let server = started();
    let (tab, pane) = tabs_of(&server).remove(0);
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[Part::Notifications]);
    frontend.looks(&tab, &[(&pane, 80, 24)]);
    let shown = format!("@{}", tab.0);
    let reminder = || server.ok(&["show", "-t", &shown, "@remind_at"]);
    // Past what seeing the tab as it came in front clears.
    std::thread::sleep(Duration::from_secs(2) * common::patience());
    let due = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    server.ok(&["set", "-t", &shown, "@remind_at", &due.to_string()]);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(reminder().trim(), due.to_string());
    let is_read = frontend.changed("the reminder told", |c| match c {
        Change::Notification { notification: n } if n.text.contains("Reminder") => Some(n.read),
        _ => None,
    });
    assert!(is_read, "in front already, it raises no banner");
    frontend.say(FrontendMessage::Input {
        pane: pane.clone(),
        input: Input::Paste { text: "x".into() },
    });
    wait_until(&server, "the reminder done with", || {
        reminder().trim().is_empty()
    });
}

/// A notice about the tab in front of a focused frontend is told, read
/// already, so nobody shows a banner for it.
#[test]
fn a_notice_of_the_tab_in_front_comes_read() {
    let server = started();
    let (tab, pane) = new_tab(&server, "claude");
    let (behind, other) = new_tab(&server, "behind");
    stand_in(&server, &pane);
    stand_in(&server, &other);
    let parts = [Part::Notifications];
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &parts);
    frontend.state("the notifications", |p| {
        matches!(p, Holds::Notifications { .. }).then_some(())
    });
    frontend.say(FrontendMessage::Notifications { shows: true });
    frontend.looks(&tab, &[(&pane, 80, 20)]);
    let mut read_of = |tab: &TabId, pane: &PaneId| {
        let asks = json!({
            "hook_event_name": "Notification",
            "message": "Claude needs your permission",
            "notification_type": "permission_prompt",
        });
        let id = format!("%{}", pane.0);
        hook(&server, &id, &asks);
        frontend.changed("the notice", |c| match c {
            Change::Notification { notification: n } if n.tab.as_ref() == Some(tab) => Some(n.read),
            _ => None,
        })
    };
    assert!(read_of(&tab, &pane));
    assert!(!read_of(&behind, &other));
}

/// An option chosen on a notification brings the next question's, which no
/// hook tells of.
#[test]
fn an_answer_from_a_notification_brings_the_next_question() {
    let server = started();
    let (_, pane) = new_tab(&server, "claude");
    stand_in(&server, &pane);
    let shown = format!("%{}", pane.0);
    let question = |name: &str, words: &str| {
        let text = format!(
            "───\n{words}\n❯ 1. Yes\n  2. No\n  3. Type something.\n\nEnter to select · Esc to cancel\n"
        );
        let file = server.home.join(name);
        std::fs::write(&file, text).unwrap();
        let print =
            r#"printf '\033[H\033[2J\033[3J'; while IFS= read -r l; do printf '%s\n' "$l"; done"#;
        format!("{print} < '{}'", file.display())
    };
    let (first, then) = (
        question("first", "Which one?"),
        question("then", "And where?"),
    );
    let line = format!("{first}; read -r l; {then}; while read -r l; do :; done");
    server.ok(&["send-keys", "-t", &shown, "-l", &line]);
    server.ok(&["send-keys", "-t", &shown, "Enter"]);
    wait_until(&server, "the question", || {
        let screen = server.ok(&["capture-pane", "-t", &shown]);
        screen.lines().any(|l| l.trim() == "Which one?") && screen.contains("Esc to cancel")
    });
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[Part::Notifications]);
    frontend.state("the notifications", |p| {
        matches!(p, Holds::Notifications { .. }).then_some(())
    });
    frontend.say(FrontendMessage::Notifications { shows: true });
    let call = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "AskUserQuestion",
        "tool_input": { "questions": [{ "question": "Which one?", "options": [] }] },
    });
    hook(&server, &shown, &call);
    let mut asked = call.clone();
    asked["hook_event_name"] = "PermissionRequest".into();
    hook(&server, &shown, &asked);
    let told = json!({
        "hook_event_name": "Notification",
        "message": "Claude has a question",
        "notification_type": "permission_prompt",
    });
    hook(&server, &shown, &told);
    let mut asks = |words: &str| {
        frontend.changed(words, |c| match c {
            Change::Notification { notification: n } if n.text.contains(words) => n.asks.clone(),
            _ => None,
        })
    };
    let ask = asks("Which one?");
    let on = Target::Prompt {
        prompt: ask.prompt.unwrap(),
    };
    let mut other = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let done = other.run(names::ANSWER, on, &[("choice", &ask.answers[0].value)]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    // The stand-in reads a line, the answer a key.
    server.ok(&["send-keys", "-t", &shown, "Enter"]);
    asks("And where?");
}

/// The views nobody has open in mission control are read for a frontend, and
/// stay as they were across an upgrade until the new build has read them.
#[test]
fn the_views_are_read_and_stay_across_an_upgrade() {
    use switchboard_protocol::state::{Standing, View};
    let server = started();
    // A Claude session no tab runs, its project's folder named for where it ran.
    let ran = server.home.canonicalize().unwrap().join("work");
    std::fs::create_dir_all(&ran).unwrap();
    let ran = ran.to_string_lossy().into_owned();
    let project: String = ran
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let project = server.home.join(".claude/projects").join(project);
    std::fs::create_dir_all(&project).unwrap();
    let now = jiff::Timestamp::now().to_string();
    let line = json!({
        "type": "user", "cwd": ran, "timestamp": now,
        "message": { "role": "user", "content": "Time the redraw" },
    });
    std::fs::write(project.join("s-past.jsonl"), format!("{line}\n")).unwrap();
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let is_read = |v: &View| {
        let is_one = ["Usage", "Resources", "Reopen"].contains(&v.title.as_str());
        is_one && v.standing != Standing::Loading
    };
    let mut read = frontend.state("the views", |p| match p {
        Holds::Views { views } => Some(views.clone()),
        _ => None,
    });
    read.retain(is_read);
    while read.len() < 3 {
        let view = frontend.changed("a view read", |c| match c {
            Change::View { view } if is_read(view) => Some(view.clone()),
            _ => None,
        });
        read.retain(|v| v.id != view.id);
        read.push(view);
    }
    let lists_it = |v: &View| format!("{:?}", v.groups).contains("s-past");
    if !read.iter().any(lists_it) {
        frontend.changed("the past session", |c| {
            matches!(c, Change::View { view } if lists_it(view)).then_some(())
        });
    }
    frontend.read.clear();
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    std::thread::sleep(Duration::from_secs(12) * common::patience());
    frontend.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    let goes_blank = |m: &ServerMessage| match m {
        ServerMessage::Changed { to, .. } => {
            matches!(&**to, Change::View { view } if view.standing == Standing::Loading
                && read.iter().any(|r| r.id == view.id))
        }
        _ => false,
    };
    assert!(
        !frontend.read.iter().any(goes_blank),
        "{:#?}",
        frontend.read
    );
}

/// A picture a Claude showed is a phone's to read only while it is sent
/// that Claude's pictures.
#[test]
fn a_phone_reads_a_shown_picture_only_while_it_is_sent_it() {
    let server = started();
    let (_, pane) = tabs_of(&server).remove(0);
    stand_in(&server, &pane);
    let id = format!("%{}", pane.0);
    let dir = server.home.join(".claude/projects/shown");
    std::fs::create_dir_all(&dir).unwrap();
    let sessions = std::fs::read_dir(server.home.join(".claude/sessions")).unwrap();
    for session in sessions {
        let read = std::fs::read_to_string(session.unwrap().path()).unwrap();
        let read: serde_json::Value = serde_json::from_str(&read).unwrap();
        let line = json!({ "type": "user", "message": { "content": "show me" } });
        let name = format!("{}.jsonl", read["sessionId"].as_str().unwrap());
        std::fs::write(dir.join(name), format!("{line}\n")).unwrap();
    }
    let file = server.dir.path().join("a.png");
    common::four_colours(&file, 16);
    let images = server.state.join("phone/images");
    let shown = || std::fs::read_dir(&images).ok()?.next()?.ok();
    wait_until(&server, "the picture kept", || {
        server.ok(&["look", "-t", &id, file.to_str().unwrap()]);
        std::thread::sleep(Duration::from_millis(200));
        shown().is_some()
    });
    let name = shown().unwrap().file_name().into_string().unwrap();
    let picture = switchboard_protocol::PictureId(name);
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &[]);
    let mut comes = |on: bool| {
        common::write_settings(
            &server.home,
            json!({ "phone": true, "phone_look_pictures": on }),
        );
        let until = common::deadline(Duration::from_secs(10));
        loop {
            let reply = phone.ask(Wanted::Picture {
                picture: picture.clone(),
            });
            if matches!(reply, Reply::Picture { .. }) == on {
                break;
            }
            assert!(Instant::now() < until, "{reply:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    comes(true);
    comes(false);
    // Nor once nothing says any more which Claude showed it.
    new_tab(&server, "another");
    server.ok(&["kill-pane", "-t", &id]);
    wait_until(&server, "its tab closed", || tabs_of(&server).len() == 1);
    comes(false);
}

/// A phone saying it has a tab in front counts only for one it may see, and
/// only while the phone app is on.
#[test]
fn a_phone_looks_only_at_the_tabs_it_may_see() {
    let server = started();
    let shell_tab = tabs_of(&server).remove(0).0;
    let (tab, pane) = new_tab(&server, "claude");
    stand_in(&server, &pane);
    new_tab(&server, "in front");
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &[]);
    let id = |tab: &TabId| format!("@{}", tab.0);
    // A finished tab's mark, which seeing the tab takes away.
    let is_ready =
        |tab: &TabId| server.run(&["show", "-t", &id(tab), "@tab_ready"]).1.trim() == "1";
    for tab in [&shell_tab, &tab] {
        server.ok(&["set", "-t", &id(tab), "@tab_ready", "1"]);
        assert!(is_ready(tab));
    }
    phone.looks(&shell_tab, &[]);
    phone.ask(Wanted::Offers {
        on: Target::Nothing,
    });
    std::thread::sleep(Duration::from_millis(1500) * common::patience());
    assert!(is_ready(&shell_tab));
    phone.looks(&tab, &[]);
    wait_until(&server, "the Claude tab seen", || !is_ready(&tab));
}

/// A page a frontend opens in a web view of its own is counted once in the
/// request audit, one it was told to go to as one it went to by itself.
#[cfg(feature = "browser")]
#[test]
fn a_page_a_frontend_opens_is_counted_once() {
    let server = started();
    let (tab, pane) = new_tab(&server, "page");
    // As the browser view marks its own pane.
    server.ok(&[
        "set",
        "-p",
        "-t",
        &format!("%{}", pane.0),
        "@browse_view",
        "1",
    ]);
    server.ok(&[
        "set",
        "-t",
        &format!("@{}", tab.0),
        "@tab_browse",
        "https://start.example.com/",
    ]);
    let mut frontend = TestFrontend::connect(&server, Frontend::Terminal, &[Part::Tabs]);
    let counted = |host: &str| {
        let days = std::fs::read_dir(server.state.join("requests"));
        let lines: String = days
            .into_iter()
            .flatten()
            .map(|day| std::fs::read_to_string(day.unwrap().path()).unwrap())
            .collect();
        lines.lines().filter(|l| l.contains(host)).count()
    };
    let at = |address: &str| FrontendMessage::Page {
        pane: Some(pane.clone()),
        address: address.into(),
    };
    let on = Target::Pane { pane: pane.clone() };
    let went = frontend.run(
        "go-to-page",
        on,
        &[("address", "https://told.example.com/")],
    );
    assert!(matches!(went, Outcome::Done(_)), "{went:?}");
    // Said twice, as a page that loads again at its address does.
    frontend.say(at("https://told.example.com/"));
    frontend.say(at("https://told.example.com/"));
    frontend.say(at("https://itself.example.com/"));
    wait_until(&server, "the pages counted", || {
        counted("itself.example.com") > 0 && counted("told.example.com") > 0
    });
    std::thread::sleep(Duration::from_millis(500) * common::patience());
    assert_eq!(counted("told.example.com"), 1);
    assert_eq!(counted("itself.example.com"), 1);
    // Gone to again where it is, it is read again.
    let on = Target::Pane { pane: pane.clone() };
    let again = [("address", "https://itself.example.com/")];
    frontend.run("go-to-page", on, &again);
    frontend.say(at("https://itself.example.com/"));
    wait_until(&server, "the page read again", || {
        counted("itself.example.com") == 2
    });
    // One beside an item of mission control's is in no pane.
    frontend.say(FrontendMessage::Page {
        pane: None,
        address: "https://beside.example.com/".into(),
    });
    wait_until(&server, "the page beside an item counted", || {
        counted("beside.example.com") == 1
    });
}

#[test]
fn a_prompt_is_canceled_by_its_id_from_the_computer_alone() {
    let server = started();
    let (_, pane) = tabs_of(&server).remove(0);
    stand_in(&server, &pane);
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &[Part::Prompts]);
    let mut mac = TestFrontend::connect(&server, Frontend::Mac, &[Part::Prompts]);
    show_prompt(&server, &pane, "Do you want to proceed?");
    let prompt = prompt_told(&mut mac, "Do you want to proceed?");
    let on = Target::Prompt { prompt };
    let cancel = [("choice", "cancel")];
    let why = refused(phone.run(names::ANSWER, on.clone(), &cancel));
    assert!(why.contains("doesn't cancel"), "{why}");
    let canceled = mac.run(names::ANSWER, on, &cancel);
    assert!(matches!(canceled, Outcome::Done(_)), "{canceled:?}");
    // Esc reaches its terminal, as the shell standing in echoes it.
    wait_until(&server, "Esc pressed", || {
        let screen = server.ok(&["capture-pane", "-t", &format!("%{}", pane.0)]);
        screen.contains("^[")
    });
}

fn offered(app: &mut TestFrontend, on: &Target) -> Vec<Offer> {
    match app.ask(Wanted::Offers { on: on.clone() }) {
        Reply::Offers { offers } => offers,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_calendar_holds_its_day_and_each_event_has_its_menu() {
    use switchboard_protocol::calendar::EventReply;
    use switchboard_protocol::state::{View, ViewHolds};
    let mut server = started();
    let now = jiff::Zoned::now();
    let date = now.date().to_string();
    let event = json!({"title": "Design review", "start": format!("{date}T15:00:00"),
        "end": format!("{date}T16:00:00"), "you": "going", "organizer": "Ana",
        "join": "https://meet.google.com/x", "link": "https://calendar.example/1",
        "attendees": [{"name": "Ana", "reply": "going"}]});
    let day = json!({"date": date, "updated": now.timestamp().as_millisecond(), "events": [event]});
    std::fs::write(server.state.join("calendar.json"), day.to_string()).unwrap();
    // The server reads it as it starts.
    server.restart();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let days = |views: &[View]| {
        let mut views = views.iter();
        views.find_map(|v| match &v.holds {
            Some(ViewHolds::Calendar(held)) if !held.days[0].events.is_empty() => {
                Some(held.clone())
            }
            _ => None,
        })
    };
    let held = app.wait("the calendar's days", |m| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
            Holds::Views { views } => days(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::View { view } => days(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    });
    assert_eq!((held.today.as_str(), held.days.len()), (&*date, 1));
    assert!(held.beyond.starts_with("Only today is saved"));
    let event = &held.days[0].events[0];
    assert_eq!(
        (&*event.title, event.you),
        ("Design review", EventReply::Going)
    );
    assert!(event.attendees[0].organizes);

    let on = Target::Item {
        view: ViewId("calendar".into()),
        item: event.item.clone(),
    };
    let offers = offered(&mut app, &on);
    let links = offers.iter().filter(|o| o.action == "open-link");
    let links: Vec<&str> = links.map(|o| &*o.choices["link"][0].value).collect();
    assert_eq!(
        links,
        [
            event.call.as_ref().unwrap().link.as_str(),
            event.link.as_deref().unwrap()
        ],
        "the pane's buttons run these"
    );
}

#[test]
fn an_on_off_setting_offers_both() {
    let server = started();
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let on = Target::Setting {
        setting: "photos".into(),
    };
    let set = offered(&mut app, &on).remove(0);
    let values: Vec<&str> = set.choices["value"].iter().map(|c| &*c.value).collect();
    assert_eq!(values, ["true", "false"]);
}

#[test]
fn a_tab_is_in_the_reopen_view_as_soon_as_it_closes() {
    let server = started();
    let dir = server.home.join("work");
    std::fs::create_dir_all(&dir).unwrap();
    server.ok(&[
        "new-tab",
        "-d",
        "-n",
        "Short job",
        "-c",
        dir.to_str().unwrap(),
    ]);
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let (tab, _) = tabs_of(&server).pop().unwrap();
    // One open under ten seconds isn't listed, counted from when the survey,
    // some six seconds apart, first saw it.
    std::thread::sleep(Duration::from_secs(20) * common::patience());
    server.ok(&["kill-tab", "-t", &format!("@{}", tab.0)]);
    app.item("reopen", "Short job");
}

#[test]
fn a_closed_tab_is_reopened_or_forgotten_from_the_apps_menu() {
    let mut server = started();
    let at = switchboard::util::now_ms() - 60_000;
    let dir = server.home.join("work");
    std::fs::create_dir_all(&dir).unwrap();
    let closing = json!({"at": at, "id": "@9", "index": 3, "name": "Old work", "tabName": "Old work",
        "kind": "closed", "path": dir, "lived": 60_000, "screen": "1.json"});
    let session = "0a1b2c3d-0000-4000-8000-000000000001";
    let talk = json!({"at": at, "id": "@8", "index": 2, "name": "Old talk", "tabName": "Old talk",
        "kind": "closed", "path": server.home, "lived": 60_000, "session": session});
    let log = format!("{closing}\n{talk}\n");
    std::fs::write(server.state.join("closed.jsonl"), log).unwrap();
    let screens = server.state.join("closed-screens");
    std::fs::create_dir_all(&screens).unwrap();
    let shot = json!({"lines": [{"text": "all done"}, {"text": "────"}]});
    std::fs::write(screens.join("1.json"), shot.to_string()).unwrap();
    // The server reads them as it starts.
    server.restart();
    server.attach(100, 30).wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let item = app.item("reopen", "Old work");
    let screen = Wanted::LastScreen { item: item.clone() };
    let Reply::LastScreen { lines } = app.ask(screen.clone()) else {
        panic!("its last screen isn't sent");
    };
    assert_eq!(lines, ["all done"]);
    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &[]);
    assert!(matches!(phone.ask(screen), Reply::Refused { .. }));
    let row = |item| Target::Item {
        view: ViewId("reopen".into()),
        item,
    };
    let (on, talk) = (row(item), row(ItemId(session.into())));
    let names =
        |offers: Vec<Offer>| -> Vec<String> { offers.into_iter().map(|o| o.action).collect() };
    // What needs the app's window is offered once it is there.
    assert_eq!(names(offered(&mut app, &on)), ["copy"]);
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let offers = names(offered(&mut app, &on));
    assert_eq!(offers, ["reopen", "copy", "forget-closed"]);

    let asked = app.run("forget-closed", on.clone(), &[]);
    let Outcome::Asks { question } = asked else {
        panic!("{asked:?}");
    };
    assert_eq!(question.list, ["Old work"]);

    let before = tabs_of(&server).len();
    // Each leaves the list at once, a conversation's before its Claude runs.
    for (at, (row, title)) in [(talk, "Old talk"), (on, "Old work")]
        .into_iter()
        .enumerate()
    {
        let done = app.run("reopen", row, &[]);
        assert!(matches!(done, Outcome::Done(_)), "{done:?}");
        assert_eq!(tabs_of(&server).len(), before + at + 1);
        app.wait("the row gone", |m| {
            let ServerMessage::Changed { to, .. } = m else {
                return None;
            };
            let Change::View { view } = &**to else {
                return None;
            };
            let mut items = view.groups.iter().flat_map(|g| &g.items);
            (view.id.0 == "reopen" && !items.any(|i| i.title.contains(title))).then_some(())
        });
    }
}

#[test]
fn a_views_own_menu_in_the_app_is_the_terminals_over_what_the_filter_leaves() {
    let server = slack_with_a_message();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    app.item("slack", "deploy");
    let on = |view: &str| Target::View {
        view: ViewId(view.into()),
    };
    let names =
        |offers: Vec<Offer>| -> Vec<String> { offers.into_iter().map(|o| o.action).collect() };
    let mut showing = |filter: &str| {
        native.send(FromNative::Viewing(Some(Viewing {
            view: "slack".into(),
            item: None,
            filter: Some(filter.into()),
            others: Vec::new(),
            day: None,
        })));
        native.settle();
    };
    showing("nothing has this");
    assert!(names(offered(&mut app, &on("slack"))).is_empty());
    showing("deploy");
    assert_eq!(names(offered(&mut app, &on("slack"))), ["dismiss-all"]);
    let dismiss = names(offered(&mut app, &on("notifications")));
    assert_eq!(dismiss, ["act-on-view"]);

    // Autopilot's own, its Pause an action of the protocol's.
    let settings = offered(&mut app, &on("autopilot"));
    assert_eq!(settings[0].choices["act"][0].value, "settings");

    // The settings file, opened in a tab of its own.
    let file = offered(&mut app, &on("settings"));
    assert_eq!(
        file[0].choices["act"][0].words,
        "Open settings.json in your editor"
    );
    // The file of the option chosen there, once one is.
    native.send(FromNative::Viewing(Some(Viewing {
        view: "settings".into(),
        item: Some("own:browser.json:default".into()),
        filter: None,
        others: Vec::new(),
        day: None,
    })));
    native.settle();
    let file = offered(&mut app, &on("settings"));
    assert_eq!(
        file[0].choices["act"][0].words,
        "Open browser.json in your editor"
    );
    let before = tabs_of(&server).len();
    let done = app.run("act-on-view", on("settings"), &[("act", "edit-file")]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    assert_eq!(tabs_of(&server).len(), before + 1);
}

// Its part closes the window as it runs, when Slack beside it is left.
#[test]
fn a_routines_session_opens_from_the_app_with_slack_beside_it() {
    let server = slack_with_a_message();
    let routines = server.state.join("routines");
    std::fs::create_dir_all(&routines).unwrap();
    let routine = json!({ "id": "r1", "name": "Daily check", "dir": server.home, "when": "",
        "schedule": { "kind": "once", "at": 4_000_000_000_i64 }, "whenMissed": "onWaking",
        "prompt": "Check the build.", "model": "", "tools": ["Read"], "paused": false, "session": "sess-1", "sessionDir": server.home, "handled": 0 });
    std::fs::write(routines.join("r1.json"), routine.to_string()).unwrap();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let on = Target::Item {
        view: ViewId("routines".into()),
        item: app.item("routines", "Daily check"),
    };
    native.send(FromNative::Viewing(Some(Viewing {
        view: "routines".into(),
        item: None,
        filter: None,
        others: vec!["slack".into()],
        day: None,
    })));
    native.settle();
    let before = tabs_of(&server).len();
    let done = app.run("act-on-item", on, &[("act", "open-session")]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    assert_eq!(tabs_of(&server).len(), before + 1);
}

#[test]
fn usage_comes_with_what_each_session_and_service_used_but_not_to_the_phone() {
    let server = started();
    let now = switchboard::util::now_ms() / 1000;
    let today = switchboard::util::ymd(&switchboard::util::local_now());
    let usage = server.state.join("usage");
    let requests = server.state.join("requests");
    std::fs::create_dir_all(&usage).unwrap();
    std::fs::create_dir_all(&requests).unwrap();
    std::fs::write(usage.join("spend-s1"), format!("{today}\t2.5\t2.5\t\t2")).unwrap();
    std::fs::write(
        usage.join(format!("spent-{today}.tsv")),
        format!("{now}\ts1\t2.5000\tOpus\n"),
    )
    .unwrap();
    let asked = format!("{now}\tGitHub\tREST\tCI\n").repeat(3);
    std::fs::write(requests.join(format!("{today}.tsv")), asked).unwrap();
    let held = |frontend: Frontend| {
        let mut app = TestFrontend::connect(&server, frontend, &[Part::Views]);
        let read = |views: &[View]| {
            views.iter().find_map(|v| match &v.holds {
                Some(ViewHolds::Usage(usage)) if usage.spent_today > 0.0 => Some(usage.clone()),
                _ => None,
            })
        };
        app.wait("the day's use", |m| match m {
            ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
                Holds::Views { views } => read(views),
                _ => None,
            }),
            ServerMessage::Changed { to, .. } => match &**to {
                Change::View { view } => read(std::slice::from_ref(view)),
                _ => None,
            },
            _ => None,
        })
    };
    let charts = held(Frontend::Mac).charts.expect("the app's charts");
    let session = &charts.today.sessions[0];
    assert_eq!((session.id.0.as_str(), session.spent), ("session:s1", 2.5));
    assert_eq!(session.models[0].name, "Opus");
    let step = session.steps[0].step as usize;
    assert!(charts.today.steps[step] <= now * 1000);
    let service = |span: &UsageSpan| {
        let services = &span.requests.as_ref().expect("the requests").services;
        let of = services.iter().find(|s| s.name == "GitHub").unwrap();
        of.steps.iter().sum::<u32>()
    };
    assert!(service(&charts.today) >= 3);
    assert_eq!(charts.week.steps.len(), 7);
    assert!(service(&charts.week) >= 3);
    assert_eq!(held(Frontend::Phone).charts, None);
}

#[test]
fn a_routine_comes_with_its_runs_its_last_output_and_what_its_keys_do() {
    let server = started();
    let routines = server.state.join("routines");
    std::fs::create_dir_all(&routines).unwrap();
    let routine = json!({ "id": "r1", "name": "Daily check", "dir": server.home, "when": "daily 9am",
        "schedule": { "kind": "once", "at": 4_000_000_000_i64 }, "whenMissed": "onWaking",
        "prompt": "Check the build.", "model": "", "tools": ["Read"], "needs": ["Bash"], "paused": false,
        "session": "", "output": "I need Bash.", "handled": 0 });
    let at = switchboard::util::now_ms() / 1000;
    let run = format!("{at}\t{at}\t\t22\t0.02\tfailed\tneeds Bash\n");
    std::fs::write(routines.join("runs-r1.tsv"), run).unwrap();
    std::fs::write(routines.join("r1.json"), routine.to_string()).unwrap();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let has_offers = |views: &[View]| {
        let view = views.iter().find(|v| v.id.0 == "routines")?;
        let item = view.groups.first()?.items.first()?;
        (!item.offers.is_empty()).then(|| view.clone())
    };
    let view = app.wait("the routine", |m| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
            Holds::Views { views } => has_offers(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::View { view } => has_offers(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    });
    assert!(
        view.line.starts_with("1 routine · next at "),
        "{}",
        view.line
    );
    assert_eq!(view.groups[0].title, "Once");
    let act = |offers: &[Offer]| -> Vec<String> {
        let acts = offers.iter().map(|o| o.choices["act"][0].value.clone());
        acts.collect()
    };
    let on = Target::View {
        view: view.id.clone(),
    };
    assert_eq!(act(&offered(&mut app, &on)), ["new"]);
    let item = &view.groups[0].items[0];
    let expected = ["allow-needed", "run-now", "edit", "pause", "delete"];
    assert_eq!(act(&item.offers), expected);
    let told = item.routine.as_ref().unwrap();
    assert!(!told.repeats && !told.paused);
    assert_eq!(told.output.as_deref(), Some("I need Bash."));
    assert_eq!(told.runs[0].outcome, RoutineOutcome::Failed);
    assert_eq!((told.runs[0].seconds, told.runs[0].spent), (22, 0.02));
    assert_eq!(told.week.len(), 7);
    assert_eq!(told.week.iter().flatten().map(|r| r.count).sum::<u32>(), 1);
}

#[test]
fn a_key_comes_with_what_the_app_draws_and_one_found_is_chosen_there() {
    let server = started();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let has_offers = |views: &[View]| {
        let view = views.iter().find(|v| v.id.0 == "keys")?;
        let mut items = view.groups.iter().flat_map(|g| &g.items);
        items.any(|i| !i.offers.is_empty()).then(|| view.clone())
    };
    let view = app.wait("the keys", |m| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
            Holds::Views { views } => has_offers(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::View { view } => has_offers(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    });
    assert_eq!(view.line, "Every key and what it does");
    let of = |keys: &str| {
        let mut items = view.groups.iter().flat_map(|g| &g.items);
        let its = items.find(|i| i.key.as_ref().is_some_and(|k| k.keys == keys));
        its.unwrap().clone()
    };
    let find = of("M-j");
    assert_eq!(find.offers[0].action, "press-key");
    assert_eq!(find.key.as_ref().unwrap().letters, ['J']);
    let own = of("M-w");
    assert!(own.key.unwrap().only.is_none());
    let sidebar = view.groups.iter().find(|g| g.title == "Sidebar").unwrap();
    assert!(sidebar.items[0].offers.is_empty());
    let only = &sidebar.items[0].key.as_ref().unwrap().only;
    assert_eq!(only.as_deref(), Some("the sidebar"));

    let viewing = |item: Option<String>| Viewing {
        view: "keys".into(),
        item,
        filter: None,
        others: Vec::new(),
        day: None,
    };
    native.send(FromNative::Viewing(Some(viewing(None))));
    native.settle();
    let on = Target::View {
        view: view.id.clone(),
    };
    let done = app.run("act-on-view", on, &[("act", "find-key")]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    let asks = "Press a key, the way you would anywhere.";
    native.wait_text(asks);
    native.key("M-j");
    native.wait_text("Search and jump");
    native.key("Enter");
    let found = viewing(Some(find.id.0.clone()));
    native.wait("the key chosen", |c| c.opened.last() == Some(&found));
}

#[test]
fn a_source_of_the_notifications_folds_and_is_dismissed_from_the_app() {
    let server = slack_with("mention", true);
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let item = app.item("notifications", "Ben");
    let group = |view: &View| {
        let is_it = view.id.0 == "notifications";
        view.groups
            .iter()
            .find(|g| is_it && g.title == "Slack")
            .cloned()
    };
    let on = Target::Item {
        view: ViewId("notifications".into()),
        item: ItemId("group:Slack".into()),
    };
    let words =
        |offers: Vec<Offer>| -> Vec<String> { offers.into_iter().map(|o| o.words).collect() };
    let menu = words(offered(&mut app, &on));
    assert_eq!(
        menu,
        [
            "Fold Slack",
            "Dismiss every notification in Slack",
            "Dismiss every notification shown"
        ]
    );
    let done = app.run("fold-source", on.clone(), &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    // Folded, its notifications are still sent, for a filter.
    let folded = app.changed("Slack folded", |c| match c {
        Change::View { view } => group(view).filter(|g| g.is_folded),
        _ => None,
    });
    assert_eq!(folded.item, Some(ItemId("group:Slack".into())));
    assert!(folded.items.iter().any(|i| i.id == item));
    assert_eq!(words(offered(&mut app, &on))[0], "Unfold Slack");

    // Asked in the app's own box, a yes dismissing them.
    app.run("dismiss-source", on, &[]);
    native.wait("the question", |c| {
        c.boxes.shown.iter().any(|b| {
            matches!(&b.what, What::Described(Described::Question(q)) if q.text == "Dismiss 1 notification in Slack?")
        })
    });
    native.key("Enter");
    app.changed("Slack's dismissed", |c| match c {
        Change::View { view } => group(view).filter(|g| {
            let sidebar = |i: &Item| i.notice.as_ref().map(|n| n.sidebar);
            g.items
                .iter()
                .all(|i| sidebar(i) == Some(InSidebar::Dismissed))
        }),
        _ => None,
    });
}

#[test]
fn a_notification_is_read_whole_on_the_computer_alone() {
    let server = slack_with("mention", true);
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let item = app.item("notifications", "Ben");
    let notice = match app.ask(Wanted::Notice { item: item.clone() }) {
        Reply::Notice { notice } => notice,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        (notice.place.as_str(), notice.view.as_deref()),
        ("#dev", Some("Slack"))
    );
    let thread = notice.thread.expect("the message's thread");
    assert_eq!(thread.messages[0].text, "a deploy question");
    // Threads aren't read with `slack_threads` off.
    assert!(!thread.reading && !notice.reading);
    let gone = app.ask(Wanted::Notice {
        item: ItemId("slack\tgone".into()),
    });
    assert!(matches!(gone, Reply::Refused { .. }), "{gone:?}");
}

// Two weeks of notifications: all are listed, and an old one's menu is had
// by asking.
#[test]
fn the_app_lists_every_notification_kept() {
    let mut server = started();
    let dir = server.state.join("notifications");
    std::fs::create_dir_all(&dir).unwrap();
    let now = switchboard::util::now_ms();
    let day = jiff::Zoned::now().strftime("%Y-%m-%d").to_string();
    let kept = |n: i64| {
        let at = now - n;
        let item = json!({ "id": format!("n{n}"), "title": format!("Notice number {n}."), "time": at,
            "target": { "url": "https://example.com/n" } });
        json!({ "source": "inbox", "id": format!("n{n}"), "at": at, "item": item, "sidebar": "older" })
    };
    let entries: Vec<_> = (0..45).rev().map(kept).collect();
    std::fs::write(dir.join(format!("{day}.json")), json!(entries).to_string()).unwrap();
    server.restart();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let on = Target::Item {
        view: ViewId("notifications".into()),
        item: app.item("notifications", "Notice number 44."),
    };
    let menu = offered(&mut app, &on);
    assert!(menu.iter().any(|o| o.action == "open-link"), "{menu:?}");
}

#[test]
fn a_messages_two_replies_and_a_tabs_menu_in_the_app_are_each_their_own() {
    let server = slack_with_a_message();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let on = Target::Item {
        view: ViewId("slack".into()),
        item: app.item("slack", "deploy"),
    };
    let replies = offered(&mut app, &on).into_iter();
    let replies: Vec<Offer> = replies.filter(|o| o.action == "reply").collect();
    assert_eq!(replies.len(), 2);
    for reply in &replies {
        let to = reply.choices["to"][0].value.as_str();
        let done = app.run("reply", on.clone(), &[("to", to)]);
        assert!(matches!(done, Outcome::Done(_)), "{done:?}");
        native.wait_text(&reply.words);
        native.key("Escape");
        native.settle();
    }

    let tab = Target::Tab {
        tab: tabs_of(&server)[0].0.clone(),
    };
    let menu: Vec<String> = offered(&mut app, &tab)
        .into_iter()
        .map(|o| o.action)
        .collect();
    for name in ["open-diff", "open-lazygit", "rename-tab", "set-tab-status"] {
        assert_eq!(menu.iter().filter(|m| *m == name).count(), 1, "{menu:?}");
    }
    let done = app.run("rename-tab", tab, &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    native.wait_text("Rename the tab");
}

#[test]
fn a_reminders_menu_in_the_app_is_its_tabs() {
    let server = TestServer::start_with_settings(r#"{"reminders": true}"#);
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let tab = Target::Tab {
        tab: tabs_of(&server)[0].0.clone(),
    };
    let done = app.run(names::REMIND, tab, &[("when", "2h")]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    let on = Target::Item {
        view: ViewId("reminders".into()),
        item: app.item("reminders", ""),
    };
    let menu: Vec<String> = offered(&mut app, &on)
        .into_iter()
        .map(|o| o.action)
        .collect();
    for name in ["go-to-tab", "remind-about-tab", "end-tab", "open-diff"] {
        assert!(menu.iter().any(|m| m == name), "{name}: {menu:?}");
    }
}

#[test]
fn the_reminders_menu_in_the_app_is_over_the_day_chosen_there() {
    let server = TestServer::start_with_settings(r#"{"reminders": true}"#);
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    native.send(FromNative::Viewing(Some(Viewing {
        view: "reminders".into(),
        item: None,
        filter: None,
        others: Vec::new(),
        day: Some("2099-11-10".into()),
    })));
    native.settle();
    let on = Target::View {
        view: ViewId("reminders".into()),
    };
    let menu = offered(&mut app, &on);
    let words: Vec<&str> = menu.iter().map(|o| o.words.as_str()).collect();
    assert_eq!(words, ["Remind me about a tab on Tue Nov 10"]);
    let done = app.run("act-on-view", on, &[("act", "remind-on")]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    let asks = "Remind me about a tab on Tue Nov 10";
    native.wait(asks, |c| format!("{:?}", c.boxes.shown).contains(asks));
    native.key("Enter");
    native.wait_text("2099-11-10 9am");
}

#[test]
fn picking_from_an_inbox_menu_in_the_app_marks_it_read_but_dismissing_doesnt() {
    let (server, linear) = inbox_of_two();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let on = |item| Target::Item {
        view: ViewId("inbox".into()),
        item,
    };
    let ben = app.item("inbox", "Ben");
    let done = app.run("dismiss", on(ben), &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    let ana = app.item("inbox", "Ana");
    let done = app.run("open-link", on(ana), &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    let told = |id: &str| {
        let seen = linear.seen();
        let mut updates = seen
            .iter()
            .filter(|r| r.query().contains("notificationUpdate"));
        updates.any(|r| r.json()["variables"]["id"] == id)
    };
    let end = common::deadline(Duration::from_secs(10));
    while !told("n2") {
        assert!(Instant::now() < end, "marked read in Linear");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!told("n1"), "a dismissed one stays unread in Linear");
}

/// Neither ticket is in a tab, nor assigned to you.
#[test]
fn an_inbox_ticket_is_read_whole_with_the_comment_that_is_new() {
    use switchboard_protocol::state::Did;
    let (server, _linear) = inbox_of_two();
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views, Part::Tickets]);
    let news = |views: &[switchboard_protocol::state::View]| {
        let inbox = views.iter().find(|v| v.id.0 == "inbox")?;
        let mut items = inbox.groups.iter().flat_map(|day| &day.items);
        items.find_map(|item| item.news.clone().filter(|news| news.by == "Ben"))
    };
    let inbox = app.wait("Ben's news", |m| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
            Holds::Views { views } => news(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::View { view } => news(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    });
    assert_eq!(inbox.did, Did::Commented);
    assert_eq!(inbox.said.as_deref(), Some("the new one"));
    let until = common::deadline(Duration::from_secs(10));
    let ticket = switchboard_protocol::TicketId("ABC-7".into());
    loop {
        let read = app.ask(Wanted::Ticket {
            ticket: ticket.clone(),
        });
        if let Reply::Ticket { ticket } = &read
            && ticket
                .about
                .iter()
                .flat_map(|about| &about.comments)
                .any(|c| Some(&c.id) == inbox.comment.as_ref())
        {
            break;
        }
        assert!(Instant::now() < until, "{read:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_setting_of_your_own_files_is_changed_from_the_apps_menu() {
    let server = started();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let on = Target::Item {
        view: ViewId("settings".into()),
        item: app.item("settings", "Paired phones"),
    };
    let done = app.run("change-setting", on, &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    native.wait("what it says", |c| !c.boxes.shown.is_empty());
}

#[test]
fn the_apps_settings_say_how_each_is_changed_and_their_menus_change_them() {
    let server = started();
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let settings_in = |views: &[View]| views.iter().find(|v| v.id.0 == "settings").cloned();
    let told = |m: &ServerMessage| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
            Holds::Views { views } => settings_in(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::View { view } => settings_in(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    };
    let option = |view: &View, id: &str| {
        let mut items = view.groups.iter().flat_map(|g| &g.items);
        let item = items.find(|i| i.id.0 == id);
        item.and_then(|i| i.option.clone())
    };
    let view = app.wait("the settings", told);
    let heading = |title: &str| {
        let mut groups = view.groups.iter();
        let group = groups.find(|g| g.title == title).expect(title);
        group.heading.as_deref()
    };
    assert_eq!(heading("Tabs and header"), None);
    assert_eq!(heading("Autopilot"), Some("Mission control"));
    assert_eq!(heading("browser.json"), Some("Your files"));
    assert_eq!(heading("keys.json"), Some("Your files"));
    let control = |id: &str| option(&view, id).expect(id).control;
    assert_eq!(control("setting:lone_pane_width"), SettingControl::Menu);
    assert_eq!(control("setting:new_tab_home"), SettingControl::Field);
    assert_eq!(control("own:keys.json:"), SettingControl::File);
    assert_eq!(
        control("setting:photos"),
        SettingControl::Switch { on: true }
    );

    let on = |id: &str| Target::Item {
        view: ViewId("settings".into()),
        item: ItemId(id.into()),
    };
    let words =
        |offers: Vec<Offer>| -> Vec<String> { offers.into_iter().map(|o| o.words).collect() };
    assert_eq!(
        words(offered(&mut app, &on("setting:diff_beside_share"))),
        [
            "the side panel",
            "50%",
            "66%",
            "75% (now)",
            "Open settings.json in your editor"
        ]
    );
    let done = app.run(
        "choose-setting",
        on("setting:diff_beside_share"),
        &[("value", "50")],
    );
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    app.wait("the share", |m| {
        let now = option(&told(m)?, "setting:diff_beside_share")?;
        (now.value == "50%" && now.changed).then_some(())
    });
    let done = app.run("change-setting", on("setting:photos"), &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    app.wait("the switch", |m| {
        let now = option(&told(m)?, "setting:photos")?;
        (now.control == SettingControl::Switch { on: false }).then_some(())
    });
    app.run("type-setting", on("setting:new_tab_home"), &[]);
    native.wait("the folder asked for", |c| !c.boxes.shown.is_empty());
}

/// Has a pane's shell run a program, its screen cleared first.
fn runs(server: &TestServer, pane: &PaneId, program: &str) {
    let pane = format!("%{}", pane.0);
    let line = format!(r"printf '\033[H\033[2J\033[3J\033[3H'; {program}");
    server.ok(&["send-keys", "-t", &pane, "-l", &line]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
}

/// A program counting on its pane's first row, a number every `gap` seconds.
fn counting(gap: &str) -> String {
    let count =
        r#"$|=1; for(;;) { printf "\e7\e[H%06d\e8", $n++; select undef, undef, undef, $gap }"#;
    format!("perl -e '$gap = {gap}; {count}'")
}

/// The text of the rows a pane's screen changed by.
fn drawn(change: &ServerMessage, pane: &PaneId) -> Option<String> {
    let ServerMessage::Changed { to, .. } = change else {
        return None;
    };
    let lines = match &**to {
        Change::Grid { grid } if grid.pane == *pane => &grid.lines,
        _ => return None,
    };
    let runs = lines.iter().flat_map(|row| &row.runs);
    Some(
        runs.flat_map(|run| run.cells.concat().chars().collect::<Vec<_>>())
            .collect(),
    )
}

/// Types the alphabet with `echoed`, which types a letter and waits for all
/// typed so far to come back, until all but a few of a round take far under the
/// 16 ms screens are otherwise held to. A busy computer has slow rounds.
fn echoes_skip_the_limit(server: &TestServer, mut echoed: impl FnMut(char, &str)) {
    let until = common::deadline(Duration::from_secs(20));
    let mut slowest = Vec::new();
    loop {
        let mut line = String::new();
        let mut took: Vec<Duration> = ('a'..='z')
            .zip(0..)
            .map(|(c, n)| {
                line.push(c);
                // Never in step with what else draws.
                std::thread::sleep(Duration::from_millis(20 + n * 7 % 20));
                let typed = Instant::now();
                echoed(c, &line);
                typed.elapsed()
            })
            .collect();
        took.sort();
        let most = took[20];
        if most < Duration::from_millis(4) {
            return;
        }
        slowest.push(most);
        assert!(Instant::now() < until, "{slowest:?}\n{}", server.log());
        echoed('\n', "");
    }
}

#[test]
fn a_keys_echo_is_sent_at_once_while_another_pane_draws() {
    let server = started();
    let (_, busy) = new_tab(&server, "busy");
    let (_, quiet) = new_tab(&server, "quiet");
    let parts = [&busy, &quiet].map(|pane| Part::Grid { pane: pane.clone() });
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &parts);
    runs(&server, &quiet, "echo ready; cat");
    frontend.wait("cat", |m| {
        drawn(m, &quiet).filter(|text| text.trim_start().starts_with("ready"))
    });
    runs(&server, &busy, &counting("0.005"));
    frontend.wait("the count", |m| {
        drawn(m, &busy).filter(|text| text.starts_with("00"))
    });
    echoes_skip_the_limit(&server, |c, line| {
        frontend.read.clear();
        let code = match c {
            '\n' => KeyCode::Enter,
            c => KeyCode::Char(c),
        };
        frontend.say(FrontendMessage::Input {
            pane: quiet.clone(),
            input: Input::Key {
                code,
                held: Held::default(),
            },
        });
        frontend.wait("the echo", |m| {
            drawn(m, &quiet).filter(|text| text.contains(line))
        });
    });
}

#[test]
fn a_key_of_the_apps_is_echoed_at_once_in_a_pane_that_draws() {
    let server = started();
    let mut app = NativeClient::attach(&server, 100, 30);
    let pane = app.pane.unwrap();
    let program = format!("{} & cat", counting("0.02"));
    runs(&server, &PaneId(pane.0), &program);
    app.wait("the count", |a| {
        let rows = a.text_of(pane);
        rows.first().is_some_and(|row| row.starts_with("0000"))
    });
    echoes_skip_the_limit(&server, |c, line| {
        app.type_text(&c.to_string());
        app.wait("the echo", |a| {
            // The rounds before are still on the rows above.
            let row = a.grids[&pane].cursor.map(|at| usize::from(at.row));
            row.is_some_and(|row| a.text_of(pane)[row].trim_end() == line)
        });
    });
}

#[test]
fn a_pane_not_typed_in_is_sent_at_most_every_16_ms() {
    let server = started();
    let (_, pane) = new_tab(&server, "busy");
    let parts = [Part::Grid { pane: pane.clone() }];
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &parts);
    runs(&server, &pane, &counting("0.002"));
    frontend.wait("the count", |m| {
        drawn(m, &pane).filter(|text| text.starts_with("00"))
    });
    let from = Instant::now();
    for _ in 0..60 {
        frontend.wait("the next number", |m| drawn(m, &pane));
    }
    // A few may have waited to be read.
    let least = Duration::from_millis(16) * 50;
    assert!(from.elapsed() >= least, "{:?}", from.elapsed());
}

#[test]
fn a_frame_held_back_comes_whole_after_a_key() {
    let server = started();
    let (_, pane) = new_tab(&server, "frames");
    let parts = [Part::Grid { pane: pane.clone() }];
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &parts);
    let frames = r#"$|=1; print "ready"; while (sysread STDIN, $c, 1) { print "\e[?2026h\e[Hfirst-$c"; select undef, undef, undef, 0.03; print "\e[5Hlast-$c\e[?2026l" }"#;
    runs(
        &server,
        &pane,
        &format!("stty raw -echo; perl -e '{frames}'"),
    );
    frontend.wait("the program", |m| {
        drawn(m, &pane).filter(|text| text.trim_start().starts_with("ready"))
    });
    for c in 'a'..='j' {
        frontend.say(FrontendMessage::Input {
            pane: pane.clone(),
            input: Input::Key {
                code: KeyCode::Char(c),
                held: Held::default(),
            },
        });
        let (first, last) = (format!("first-{c}"), format!("last-{c}"));
        let frame = frontend.wait("the frame", |m| {
            drawn(m, &pane).filter(|text| text.contains(&first) || text.contains(&last))
        });
        assert!(frame.contains(&first) && frame.contains(&last), "{frame}");
    }
}

#[test]
fn the_work_map_is_the_apps_view_of_the_worktrees_and_counts_the_chosen_ones_branch() {
    use switchboard_protocol::state::Item;
    use switchboard_protocol::work_map::BranchCounts;
    let server = started();
    let repo = server.dir.path().join("repo");
    let tree = server.dir.path().join("wt-map");
    git(server.dir.path(), &["init", "-q", "-b", "main", "repo"]);
    git(&repo, &["config", "user.name", "Sam"]);
    git(&repo, &["config", "user.email", "sam@example.com"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    let path = tree.to_str().unwrap();
    git(&repo, &["worktree", "add", "-q", "-b", "feat-map", path]);
    git(&tree, &["commit", "-q", "--allow-empty", "-m", "one more"]);
    server.ok(&["new-tab", "-d", "-c", repo.to_str().unwrap()]);
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let on = |item: Option<ItemId>| {
        FromNative::Viewing(Some(Viewing {
            view: "work-map".into(),
            item: item.map(|item| item.0),
            filter: None,
            others: Vec::new(),
            day: None,
        }))
    };
    // The worktrees are read though it isn't in front yet.
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    fn chosen(view: &View) -> Option<&Item> {
        let mut items = view.groups.iter().flat_map(|g| &g.items);
        items.find(|i| i.mapped.as_ref().is_some_and(|w| w.branch == "feat-map"))
    }
    let listed = |views: &[View]| {
        let map = views.iter().find(|v| v.id.0 == "work-map")?;
        chosen(map).map(|item| (map.clone(), item.clone()))
    };
    let (map, item) = app.wait("the worktree on the map", |m| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
            Holds::Views { views } => listed(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::View { view } => listed(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    });
    assert_eq!((map.heading.as_str(), map.title.as_str()), ("Work", "Map"));
    // The app has that one of its own.
    let words = map.offers.iter().map(|o| o.words.as_str());
    assert!(!words.clone().any(|w| w.contains("needs you")), "{words:?}");
    let Some(ViewHolds::WorkMap { repositories }) = &map.holds else {
        panic!("{:?}", map.holds);
    };
    let work = item.mapped.unwrap();
    assert!(repositories.iter().any(|r| r.key == work.repository));
    assert_eq!((work.counts, item.tab), (None, None));
    assert!(item.offers.iter().any(|o| o.allowed), "{:?}", item.offers);
    native.send(on(Some(item.id)));
    let counts = app.changed("its branch counted", |c| match c {
        Change::View { view } if view.id.0 == "work-map" => chosen(view)?.mapped.clone()?.counts,
        _ => None,
    });
    let one_ahead = BranchCounts {
        ahead: Some(1),
        to_push: None,
    };
    assert_eq!(counts, one_ahead);
    // It is kept true once another is chosen.
    git(
        &tree,
        &["commit", "-q", "--allow-empty", "-m", "and another"],
    );
    native.send(on(None));
    app.changed("its branch counted again", |c| match c {
        Change::View { view } if view.id.0 == "work-map" => {
            let counts = chosen(view)?.mapped.clone()?.counts?;
            (counts.ahead == Some(2)).then_some(())
        }
        _ => None,
    });
}

/// The Slack view with these in its file, a kept thread of the first with a
/// picture in it, and threads read when `threads` is on.
fn slack_of(threads: bool) -> TestServer {
    slack_of_kind("channel", threads, false)
}

/// The same with messages of this kind, and the sidebar when asked.
fn slack_of_kind(kind: &str, threads: bool, sidebar: bool) -> TestServer {
    let settings = json!({ "view_slack": true, "slack_threads": threads,
        "slack_background": false, "photos": false, "sidebar": sidebar, "phone": true });
    let server = TestServer::start_with_settings(&settings.to_string());
    std::fs::create_dir_all(&server.state).unwrap();
    let now = switchboard::util::now_ms();
    let ts = |ago: i64| format!("{}.000100", now / 1000 - ago);
    let message = |channel: &str, place: &str, from: &str, text: &str, ago: i64| {
        json!({ "kind": kind, "channel": channel, "from": from, "where": place,
            "text": text, "ts": ts(ago), "link": "https://acme.slack.com/archives/C1/p1" })
    };
    let kept = json!({ format!("C1:{}", ts(500)): { "read": now, "replies": 1, "messages": [
        { "user": "U1", "from": "Ana", "text": "The banner jumps", "ts": ts(500),
            "files": [{ "id": "F1", "name": "banner.png", "mimetype": "image/png" }] },
        { "user": "U2", "from": "Ben", "text": "On my phone too", "ts": ts(400),
            "reactions": [{ "name": "eyes", "count": 2, "mine": true }] },
    ] } });
    std::fs::write(server.state.join("slack-threads.json"), kept.to_string()).unwrap();
    let files = server.home.join(".cache/switchboard/slack-files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("F1.png"), b"\x89PNG\r\n\x1a\nthe picture").unwrap();
    let items = json!({ "checked": now, "items": [
        message("C1", "#web", "Ana", "The banner jumps", 500),
        message("C2", "#ops", "Cy", "Deploy at noon", 300),
    ] });
    std::fs::write(server.state.join("slack.json"), items.to_string()).unwrap();
    server
}

fn slack_row(app: &mut TestFrontend, words: &str) -> switchboard_protocol::state::Item {
    let row = |views: &[View]| {
        let slack = views.iter().find(|v| v.id.0 == "slack")?;
        let mut items = slack.groups.iter().flat_map(|g| &g.items);
        let row = items.find(|i| i.detail.contains(words))?;
        // Its kept thread is taken in a moment after the server starts.
        let has_thread = row.slack.as_ref().is_some_and(|s| s.replies > 0);
        has_thread.then(|| row.clone())
    };
    app.wait("the row", |m| match m {
        ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
            Holds::Views { views } => row(views),
            _ => None,
        }),
        ServerMessage::Changed { to, .. } => match &**to {
            Change::View { view } => row(std::slice::from_ref(view)),
            _ => None,
        },
        _ => None,
    })
}

#[test]
fn a_slack_row_says_its_section_and_its_thread_is_asked_for_by_itself() {
    let server = slack_of(true);
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let row = slack_row(&mut app, "banner");
    let slack = row.slack.unwrap();
    assert_eq!(slack.section.title, "web");
    assert_eq!(slack.place, "#web");
    assert_eq!((slack.by.name.as_str(), slack.replies), ("Ana", 1));

    let on = Target::Item {
        view: ViewId("slack".into()),
        item: row.id.clone(),
    };
    let asked = Wanted::SlackThread { item: row.id };
    let Reply::SlackThread { thread } = app.ask(asked.clone()) else {
        panic!("no thread");
    };
    assert_eq!((thread.place.as_str(), thread.replies), ("#web", 1));
    let said: Vec<_> = thread.messages.iter().map(|m| m.by.name.as_str()).collect();
    assert_eq!(said, ["Ana", "Ben"]);
    assert_eq!(thread.messages[1].reactions[0].emoji, "👀");
    assert!(!thread.reading);
    let file = &thread.messages[0].files[0];
    let gone = app.run("play-media", on, &[("file", "F9")]);
    refused(gone);
    assert!(file.kept);
    let picture = file.picture.clone().unwrap();
    let Reply::Picture { media, .. } = app.ask(Wanted::Picture { picture }) else {
        panic!("no picture");
    };
    assert_eq!(media, "image/png");

    let mut phone = TestFrontend::connect(&server, Frontend::Phone, &[Part::Tabs]);
    assert!(matches!(phone.ask(asked), Reply::Refused { .. }));
}

#[test]
fn a_slack_notification_has_the_thread_of_its_row_in_the_slack_view() {
    let server = slack_of_kind("mention", true, true);
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let row = slack_row(&mut app, "banner");
    let item = app.item("notifications", "Ana");
    let Reply::Notice { notice } = app.ask(Wanted::Notice { item }) else {
        panic!("no notification");
    };
    assert_eq!(notice.view.as_deref(), Some("Slack"));
    let thread = notice.thread.unwrap();
    assert_eq!(thread.item, row.id, "its files open from there");
    let Reply::SlackThread { thread: its } = app.ask(Wanted::SlackThread { item: row.id }) else {
        panic!("no thread");
    };
    assert_eq!(thread, its);
    assert_eq!(thread.messages.len(), 2);
}

#[test]
fn only_the_section_the_app_shows_has_its_slack_messages_seen() {
    let server = slack_of(false);
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut app = TestFrontend::connect(&server, Frontend::Mac, &[Part::Views]);
    let item = app.item("slack", "Deploy");
    let slack = |item: Option<String>| Viewing {
        view: "slack".into(),
        item,
        filter: None,
        others: Vec::new(),
        day: None,
    };
    let seen = server.state.join("slack-seen-items.json");
    // Nothing of it is known to show until a row is named.
    native.send(FromNative::Viewing(Some(slack(None))));
    native.send(FromNative::Viewing(None));
    native.settle();
    assert!(!seen.exists());
    native.send(FromNative::Viewing(Some(slack(Some(item.0)))));
    native.settle();
    native.send(FromNative::Viewing(None));
    native.wait("the message seen", |_| seen.exists());
    assert!(!server.state.join("slack-seen").exists(), "all taken");
}
