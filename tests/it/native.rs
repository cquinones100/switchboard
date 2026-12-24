//! A native client (src/mux/native): one of the test's own attached beside
//! a terminal, sent the screen as data, pictures and PDFs as bytes and a
//! browser view's page as its address, and handed over by an upgrade.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::common::{self, TestServer};
use switchboard::mux::TabId;
use switchboard::mux::input::{Key, Mouse, MouseButton, MouseKind};
use switchboard::mux::native::VERSION;
use switchboard::mux::native::wire::{
    Boxes, Color, Command, Data, FromNative, History, Keys, Meta, Mission, Notice, Page, Row,
    Screen, ToNative, Viewed, Viewing, Waiting, What, Window,
};
use switchboard::mux::proto::{self, ClientMsg, ServerMsg};
use switchboard_ui::describe::Described;

pub struct NativeClient {
    stream: UnixStream,
    rx: mpsc::Receiver<ServerMsg>,
    pub cells: Vec<Vec<String>>,
    /// The last screen but its cells.
    pub screen: Screen,
    pub notices: Vec<Notice>,
    pub waiting: Option<Waiting>,
    pub hellos: Vec<u32>,
    /// Each picture sent, by its key, in order.
    pub pictures: Vec<(u64, u32, u32, Vec<u8>)>,
    /// Each PDF sent, by its key.
    pub pdfs: Vec<(u64, Vec<u8>)>,
    pub boxes: Boxes,
    pub mission: Option<Box<Mission>>,
    pages: HashMap<TabId, Option<Page>>,
    pages_told: usize,
    history: Option<History>,
    keys: Option<Keys>,
    pub commands: Vec<Command>,
    /// How many times it was told to open its palette.
    pub palettes: usize,
    /// The colors of the ⊞ on the top line, its text's and its background's.
    pub mission_button: Option<(Color, Color)>,
    clipboard: Vec<String>,
    exit: Option<Option<String>>,
    /// The files it was asked to show in Quick Look.
    pub previews: Vec<Vec<String>>,
    /// Whether Spotlight's index is to be kept, each time it was said, and
    /// how many times the tabs were said to change.
    spotlight: Vec<bool>,
    tabs_changed: usize,
    /// The views it was told to open its own window on, in order, and how
    /// many times to close it.
    pub opened: Vec<Viewing>,
    pub closed: usize,
    /// Each view of its own it was told to open or close, and what one was
    /// told to do.
    pub views: Vec<Option<Viewed>>,
    pub view_runs: Vec<String>,
    pub view_pictures: Vec<(String, u64)>,
}

impl NativeClient {
    pub fn attach(server: &TestServer, cols: u16, rows: u16) -> NativeClient {
        NativeClient::attach_speaking(server, cols, rows, VERSION, true, false)
    }

    /// One that draws mission control's views itself, as the macOS app does.
    pub fn attach_drawing_views(server: &TestServer, cols: u16, rows: u16) -> NativeClient {
        NativeClient::attach_speaking(server, cols, rows, VERSION, true, true)
    }

    fn attach_speaking(
        server: &TestServer,
        cols: u16,
        rows: u16,
        version: u32,
        quick_look: bool,
        own_views: bool,
    ) -> NativeClient {
        let mut stream = UnixStream::connect(server.socket()).expect("the server answers");
        stream
            .write_all(&proto::encode_client(&ClientMsg::Attach {
                session: None,
                cols,
                rows,
                term: "test-app".into(),
                xpixel: cols * 10,
                ypixel: rows * 20,
                scale: None,
                cwd: None,
                native: Some(version),
                quick_look,
                own_views,
            }))
            .unwrap();
        let mut reader = stream.try_clone().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(Some(msg)) = proto::read_server(&mut reader) {
                if tx.send(msg).is_err() {
                    return;
                }
            }
        });
        NativeClient {
            stream,
            rx,
            cells: Vec::new(),
            screen: Screen::default(),
            notices: Vec::new(),
            waiting: None,
            hellos: Vec::new(),
            pictures: Vec::new(),
            pdfs: Vec::new(),
            boxes: Boxes::default(),
            mission: None,
            pages: HashMap::new(),
            pages_told: 0,
            history: None,
            keys: None,
            commands: Vec::new(),
            palettes: 0,
            mission_button: None,
            clipboard: Vec::new(),
            exit: None,
            previews: Vec::new(),
            spotlight: Vec::new(),
            tabs_changed: 0,
            opened: Vec::new(),
            closed: 0,
            views: Vec::new(),
            view_runs: Vec::new(),
            view_pictures: Vec::new(),
        }
    }

    pub fn send(&mut self, sent: FromNative) {
        let msg = proto::encode_client(&ClientMsg::Native(sent));
        self.stream.write_all(&msg).unwrap();
    }

    #[cfg(feature = "net")]
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let msg = proto::encode_client(&ClientMsg::Resize {
            cols,
            rows,
            xpixel: cols * 10,
            ypixel: rows * 20,
            scale: None,
        });
        self.stream.write_all(&msg).unwrap();
    }

    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let name = match c {
                '\n' => "Enter".to_string(),
                ' ' => "Space".to_string(),
                c => c.to_string(),
            };
            let key = Key::parse(&name).unwrap_or_else(|| panic!("no key {name}"));
            self.send(FromNative::Key(key));
        }
    }

    fn take(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Native(ToNative::Hello { version }) => self.hellos.push(version),
            ServerMsg::Native(ToNative::Frame(mut s)) => {
                let blank = vec![" ".to_string(); s.cols.into()];
                if s.whole {
                    self.cells = vec![blank; s.rows.into()];
                }
                let changed = std::mem::take(&mut s.changed);
                let mut runs = changed.iter().flat_map(|row| &row.runs);
                if let Some(run) = runs.find(|run| run.cells.iter().any(|c| c == "⊞")) {
                    self.mission_button = Some((run.fg, run.bg));
                }
                put(&mut self.cells, &changed, 0);
                self.screen = s;
            }
            ServerMsg::Native(ToNative::History(h)) => self.history = Some(h),
            ServerMsg::Native(ToNative::Page { tab, shown }) => {
                self.pages_told += 1;
                self.pages.insert(tab, shown);
            }
            ServerMsg::Native(ToNative::Keys(keys)) => self.keys = Some(keys),
            ServerMsg::Native(ToNative::Commands(list)) => self.commands = list,
            ServerMsg::Native(ToNative::Palette {}) => self.palettes += 1,
            ServerMsg::Native(ToNative::Clipboard(text)) => self.clipboard.push(text),
            ServerMsg::Native(ToNative::Notice(notice)) => self.notices.push(notice),
            ServerMsg::Native(ToNative::Waiting(waiting)) => self.waiting = Some(waiting),
            ServerMsg::Native(ToNative::Preview { files }) => self.previews.push(files),
            ServerMsg::Native(ToNative::Spotlight { on }) => self.spotlight.push(on),
            ServerMsg::Native(ToNative::TabsChanged {}) => self.tabs_changed += 1,
            ServerMsg::Native(ToNative::Boxes(boxes)) => self.boxes = boxes,
            ServerMsg::Native(ToNative::Mission(mission)) => self.mission = mission,
            ServerMsg::Native(ToNative::OpenView(viewing)) => self.opened.push(viewing),
            ServerMsg::Native(ToNative::CloseViews {}) => self.closed += 1,
            ServerMsg::Native(ToNative::View { shown, .. }) => self.views.push(shown),
            ServerMsg::Native(ToNative::ViewRun { offer, .. }) => self.view_runs.push(offer),
            ServerMsg::Native(ToNative::ViewPicture { of, key, .. }) => {
                self.view_pictures.push((of, key.unwrap()))
            }
            ServerMsg::Native(_) => {}
            ServerMsg::NativeData { what, bytes } => match what {
                Data::Picture { key, width, height } => {
                    self.pictures.push((key, width, height, bytes));
                }
                Data::Pdf { key } => self.pdfs.push((key, bytes)),
            },
            ServerMsg::Exit { message } => self.exit = Some(message),
            other => panic!("a native client was sent {other:?}"),
        }
    }

    /// Takes what comes until `pred`.
    pub fn wait(&mut self, what: &str, pred: impl Fn(&NativeClient) -> bool) {
        let deadline = common::deadline(Duration::from_secs(10));
        while !pred(self) {
            if let Ok(msg) = self.rx.recv_timeout(Duration::from_millis(50)) {
                self.take(msg);
            }
            assert!(
                Instant::now() < deadline,
                "no {what}:\n{}\n{:?}\n{:?}",
                self.lines().join("\n"),
                self.boxes,
                self.exit
            );
        }
    }

    /// Takes what comes for a moment.
    pub fn settle(&mut self) {
        while let Ok(msg) = self.rx.recv_timeout(Duration::from_millis(300)) {
            self.take(msg);
        }
    }

    pub fn lines(&self) -> Vec<String> {
        self.cells.iter().map(|row| row.concat()).collect()
    }

    pub fn wait_text(&mut self, text: &str) {
        self.wait(text, |c| c.lines().iter().any(|l| l.contains(text)));
    }
}

/// A key by its notation, as the app sends one.
pub fn key(notation: &str) -> FromNative {
    FromNative::Key(Key::parse(notation).unwrap())
}

/// Puts rows numbered from `first` into cells.
fn put(cells: &mut [Vec<String>], rows: &[Row], first: u32) {
    for row in rows {
        for run in &row.runs {
            for (i, cell) in run.cells.iter().enumerate() {
                cells[(row.y - first) as usize][usize::from(run.x) + i] = cell.clone();
            }
        }
    }
}

fn first_pane(server: &TestServer) -> serde_json::Value {
    server.list()["sessions"][0]["tabs"][0]["panes"][0].clone()
}

#[test]
fn a_native_client_gets_data_while_a_terminal_gets_escapes_and_both_type_in_one_pane() {
    let server = TestServer::start();
    let mut terminal = server.attach_as("xterm-ghostty", 100, 30);
    terminal.wait_text("$");
    let mut native = NativeClient::attach(&server, 90, 24);
    native.wait_text("$");
    assert_eq!(native.hellos, [VERSION]);
    assert_eq!((native.screen.cols, native.screen.rows), (90, 24));
    native.type_text("echo from''-app\n");
    native.wait_text("from-app");
    terminal.wait_text("from-app");
    // Its grid sizes the panes.
    let pane = first_pane(&server);
    let area = native.screen.panes[0].clone();
    assert_eq!(pane["rows"], area.rows);
    assert_eq!(pane["cols"], area.cols);
    assert!(area.rows < 24 && area.cols <= 90, "{area:?}");
    terminal.type_text("echo from''-terminal\r");
    terminal.wait_text("from-terminal");
    native.send(FromNative::Paste("echo past''ed".into()));
    native.type_text("\n");
    native.wait_text("pasted");
    native.wait_text("from-terminal");
    assert!(common::sent(&terminal.raw, b"\x1b["));
    // A larger grid sizes them larger.
    let resize = ClientMsg::Resize {
        cols: 120,
        rows: 40,
        xpixel: 1200,
        ypixel: 800,
        scale: None,
    };
    native
        .stream
        .write_all(&proto::encode_client(&resize))
        .unwrap();
    native.wait("the larger screen", |c| c.screen.rows == 40);
    native.type_text("true\n");
    native.wait("a larger pane", |c| c.screen.panes[0].rows > area.rows);
    assert_eq!(first_pane(&server)["rows"], native.screen.panes[0].rows);
}

#[test]
fn a_screen_names_its_tab_and_says_whether_it_is_light() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 90, 24);
    native.wait_text("$");
    assert!(!native.screen.light);
    let tab = server.list()["sessions"][0]["tabs"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    server.ok(&["set", "-t", &tab, "@tab_name", "planning"]);
    native.wait("the tab's name", |c| c.screen.title.contains("planning"));
    common::write_settings(&server.home, serde_json::json!({ "theme": "light" }));
    native.wait("a light screen", |c| c.screen.light);
}

#[test]
fn the_menu_bar_lists_the_palettes_commands_by_the_keys_they_are_pressed_with() {
    let server = TestServer::start_with_settings(r#"{"mac_meta_key": "cmd"}"#);
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait("the commands", |c| !c.commands.is_empty());
    let list = native.commands.clone();
    let bindings = switchboard::mux::keys::Bindings::default();
    let palette = switchboard::ui::palette::entries(&bindings, true, true, &[]);
    let missing: Vec<&str> = palette
        .iter()
        .filter(|e| !list.iter().any(|c| c.name == e.action.name()))
        .map(|e| e.words.as_str())
        .collect();
    assert_eq!(missing, Vec::<&str>::new());
    let one = |list: &[Command], name: &str| list.iter().find(|c| c.name == name).cloned();
    assert!(!one(&list, "diff").unwrap().hidden);
    let pressed = |keys: &Keys, key: &str| {
        let key = Key::parse(key).unwrap();
        keys.bound.iter().find(|(_, k)| *k == key).map(|(p, _)| *p)
    };
    let keys = native
        .keys
        .clone()
        .expect("the keys come before the commands");
    assert_eq!(pressed(&keys, "M-c"), Key::parse("C-M-c"));
    // keys.json read again, with a key of the Mac's own bound, and the key
    // another would have moved to.
    std::fs::write(
        server.home.join(".config/switchboard/keys.json"),
        r#"{"root": {"C-M-c": "zoom", "M-d": null, "M-q": "diff"}}"#,
    )
    .unwrap();
    native.wait("the new keys", |c| {
        c.commands
            .iter()
            .any(|c| c.name == "diff" && c.key == Key::parse("C-M-S-q"))
    });
    let keys = native.keys.clone().unwrap();
    assert_eq!(pressed(&keys, "M-c"), Key::parse("C-M-S-c"));
    assert_eq!(pressed(&keys, "M-d"), None);
}

#[test]
fn a_command_says_which_core_action_it_is_and_whose() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait("the commands", |c| !c.commands.is_empty());
    let one = |name: &str| native.commands.iter().find(|c| c.name == name).unwrap();
    let claude = one("new-claude-tab");
    assert_eq!(claude.actions, ["new-claude"]);
    assert_eq!(one("toggle-pin").actions, ["flag", "unflag"]);
    assert!(!claude.own && one("mission-control").own);
    assert!(one("diff").actions.is_empty());
    assert!(claude.tags.len() > 1 && claude.tags[0] == claude.menu);
    assert!(!claude.detail.is_empty());
}

#[test]
fn the_app_is_told_to_open_a_palette_of_its_own_by_whatever_opens_the_servers() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 40);
    native.wait_text("$");
    let palette = native.keys.clone().unwrap().palette;
    assert_eq!(
        (palette.key, palette.written.as_str()),
        (Key::parse("M-p"), "⌥P")
    );
    let pane = native.screen.panes[0].pane;
    assert_eq!(native.screen.pane, Some(pane));
    native.send(key("M-p"));
    native.wait("its palette", |c| c.palettes == 1);
    // Esc in a box a command picked in it opened goes back to it.
    native.send(FromNative::Picked("search-everything".into()));
    native.send(FromNative::Run("search-everything".into()));
    native.wait_text("Search");
    native.send(key("Escape"));
    native.wait("back to it", |c| c.palettes == 2);
    // Over mission control, and by a command.
    native.send(FromNative::Run("mission-control".into()));
    native.wait("mission control", |c| c.boxes.front == Window::Mission);
    server.ok(&["press", "palette"]);
    native.wait("it again", |c| c.palettes == 3);
    assert!(native.boxes.shown.is_empty());
    // For another tab, it comes once that tab is the one shown.
    server.ok(&["new-tab", "-d"]);
    let other = server.list()["sessions"][0]["tabs"][1]["id"].clone();
    let other = TabId(other.as_str().unwrap()[1..].parse().unwrap());
    assert_ne!(native.screen.tab, Some(other));
    native.send(FromNative::Open(other));
    native.send(key("M-p"));
    native.wait("it for the other tab", |c| c.palettes == 4);
    assert_eq!(native.screen.tab, Some(other));
    // Bound after the prefix, it has no one key.
    std::fs::write(
        server.home.join(".config/switchboard/keys.json"),
        r#"{"root": {"M-p": null}, "prefix": {"y": "palette"}}"#,
    )
    .unwrap();
    native.wait("the new keys", |c| {
        let palette = &c.keys.as_ref().unwrap().palette;
        palette.key.is_none() && palette.written == "⌥B Y"
    });
}

#[test]
fn the_keys_and_the_menu_bar_follow_the_m_key_as_its_setting_changes() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    let shows = |c: &NativeClient, meta: Meta, written: &str| {
        let is_marked = |c: &Command| c.name == "focus-claude" && c.written == written;
        c.keys.as_ref().is_some_and(|k| k.meta == meta) && c.commands.iter().any(is_marked)
    };
    native.wait("Option's keys", |c| shows(c, Meta::Option, "⌥C"));
    let keys = native.keys.clone().unwrap();
    assert!(keys.kept.is_empty() && keys.bound.iter().all(|(p, k)| p == k));
    common::write_settings(&server.home, serde_json::json!({ "mac_meta_key": "cmd" }));
    native.wait("Cmd's keys", |c| shows(c, Meta::Cmd, "⌃⌘C"));
    common::write_settings(&server.home, serde_json::json!({}));
    native.wait("Option's again", |c| shows(c, Meta::Option, "⌥C"));
}

#[test]
fn a_command_chosen_in_the_menu_bar_runs_and_a_hidden_one_doesnt() {
    let server = TestServer::start_with_settings(r#"{"linear": false}"#);
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    native.wait("the commands", |c| !c.commands.is_empty());
    let search = native.commands.iter().find(|c| c.name == "search-linear");
    assert!(search.expect("listed though Linear is off").hidden);
    native.send(FromNative::Run("search-linear".into()));
    native.send(FromNative::Run("split-right".into()));
    native.wait("two panes", |c| c.screen.panes.len() == 2);
    assert!(!server.state.join("palette/recent").exists());
    // A key after the prefix, as the app sends the two.
    native.send(key("M-b"));
    native.send(key("%"));
    native.wait("three panes", |c| c.screen.panes.len() == 3);
    assert!(!native.lines().concat().contains("Search Linear"));
}

#[test]
fn a_command_with_a_macs_key_waits_for_the_box_that_is_up() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    native.wait("the commands", |c| !c.commands.is_empty());
    let asks = |c: &NativeClient| {
        let shown = c.boxes.shown.iter();
        shown
            .filter(|b| matches!(&b.what, What::Described(Described::Question(_))))
            .count()
    };
    // The search is drawn in the workspace's own cells.
    native.send(FromNative::Run("search-everything".into()));
    native.wait_text("Search");
    native.type_text("typed");
    native.wait_text("typed");
    for name in ["close-tab", "search-everything", "new-claude-tab"] {
        native.send(FromNative::Run(name.into()));
    }
    native.type_text("more");
    native.wait_text("typedmore");
    // Nor from mission control's window, with the search left in the other.
    native.send(FromNative::Run("mission-control".into()));
    native.wait("mission control", |c| c.boxes.front == Window::Mission);
    native.send(FromNative::Run("search-everything".into()));
    native.settle();
    assert_eq!(native.boxes.front, Window::Mission);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace", |c| c.boxes.front == Window::Main);
    native.wait_text("typedmore");
    native.send(key("Escape"));
    native.wait("the search closed", |c| {
        !c.lines().concat().contains("typed")
    });
    for _ in 0..2 {
        native.send(FromNative::Run("close-tab".into()));
    }
    native.wait("the question", |c| asks(c) > 0);
    native.settle();
    assert_eq!(asks(&native), 1);
}

#[test]
fn the_app_in_fronts_commands_are_listed_while_it_is_in_front() {
    let server = TestServer::start();
    let notes = server.home.join("Notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("Plan.md"), "# Plan\n\n- [ ] a thing\n").unwrap();
    let mut native = NativeClient::attach(&server, 200, 40);
    native.wait_text("$");
    native.wait("the commands", |c| !c.commands.is_empty());
    let of_notes = |c: &NativeClient| c.commands.iter().any(|c| c.words == "Notes: New note");
    assert!(!of_notes(&native));
    let first = native.screen.tab.unwrap().to_string();
    server.ok(&["new-tab", "-n", "notes", "--", common::BIN, "notes"]);
    native.wait("Notes' own commands", of_notes);
    let new = native
        .commands
        .iter()
        .find(|c| c.words == "Notes: New note");
    let new = new.unwrap();
    assert_eq!(new.menu, "notes");
    // What `run-in-app` takes for it.
    assert_eq!(new.in_app.as_deref(), Some("New note"));
    assert!(!new.detail.is_empty() && !new.tags.is_empty());
    // One runs in the app.
    let find = native
        .commands
        .iter()
        .find(|c| c.words == "Notes: Find a note");
    let find = find.unwrap().clone();
    assert_eq!(find.written, "⌃F");
    native.send(FromNative::Run(find.name));
    native.wait_text("Find a note");
    server.ok(&["select-tab", "-t", &first]);
    native.wait("Notes' commands gone", |c| !of_notes(c));
    // Asked again as the menu bar opens, what is the same isn't sent.
    native.settle();
    native.commands.clear();
    native.send(FromNative::Commands);
    native.settle();
    assert!(native.commands.is_empty());
}

#[test]
fn an_app_behind_the_clients_own_view_has_no_commands_listed() {
    let server = TestServer::start();
    std::fs::create_dir_all(server.home.join("Notes")).unwrap();
    let mut native = NativeClient::attach_drawing_views(&server, 200, 40);
    native.wait_text("$");
    let of_notes = |c: &NativeClient| c.commands.iter().any(|c| c.words == "Notes: New note");
    server.ok(&["new-tab", "-n", "notes", "--", common::BIN, "notes"]);
    native.wait("Notes' own commands", of_notes);
    let viewing = |view: &str| Viewing {
        view: view.into(),
        item: None,
        filter: None,
        others: Vec::new(),
    };
    native.send(FromNative::Viewing(Some(viewing("tabs"))));
    native.wait("Notes' commands gone", |c| !of_notes(c));
    native.send(FromNative::Viewing(None));
    native.wait("Notes' commands again", of_notes);
}

#[test]
fn a_pane_that_takes_easy_modes_keys_is_said_and_gets_them_as_ghostty_sends_them() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    assert!(!native.screen.easy);
    native.type_text("cat -v\n");
    let pane = native.screen.panes[0].pane.to_string();
    server.ok(&["set", "-t", &pane, "@notes_cmd_keys", "1"]);
    native.wait("easy mode's pane", |c| c.screen.easy);
    native.send(key("C-M-S-s"));
    native.type_text("saved\n");
    native.wait_text("^[[115;8usaved");
    // Not while the sidebar has the keys.
    native.send(key("M-s"));
    native.wait("the sidebar's keys", |c| !c.screen.easy);
    native.send(key("M-s"));
    native.wait("the pane's keys", |c| c.screen.easy);
    // Nor under a box, which has its own Cmd-s.
    server.ok(&["press", "close-tab"]);
    native.wait("the question's keys", |c| !c.screen.easy);
    native.send(key("Escape"));
    native.wait("the pane's keys again", |c| c.screen.easy);
    // A tip hands its keys on, so they are the pane's still.
    server.ok(&["tip", "pinned"]);
    native.wait_text("Pinned.");
    assert!(native.screen.easy);
}

#[test]
fn a_key_for_the_program_is_no_binding_of_mission_controls() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 200, 40);
    native.wait_text("$");
    let first = native.screen.tab.unwrap();
    server.ok(&["new-tab", "-n", "second"]);
    native.wait("the second tab", |c| c.screen.tab != Some(first));
    native.send(key("M-Space"));
    native.wait("mission control", |c| c.mission.is_some());
    native.send(FromNative::Program(Key::parse("M-1").unwrap()));
    native.settle();
    assert_ne!(native.screen.tab, Some(first));
    native.send(key("M-1"));
    native.wait("the first tab", |c| c.screen.tab == Some(first));
}

#[test]
fn a_key_for_the_program_passes_the_bindings_and_typed_text_reaches_it() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    native.type_text("cat -v\n");
    // M-b is the prefix, and M-Left another pane.
    native.send(FromNative::Program(Key::parse("M-b").unwrap()));
    native.send(FromNative::Program(Key::parse("M-Left").unwrap()));
    native.type_text("d\n");
    native.wait_text("^[b^[[1;3Dd");
    // It ends a C-w's wait for its direction, so the h is typed.
    native.send(key("C-w"));
    native.send(FromNative::Program(Key::parse("M-b").unwrap()));
    native.type_text("here\n");
    native.wait_text("^[bhere");
    native.type_text("\u{4}");
    native.type_text("echo 日本é''x\n");
    native.wait_text("日本éx");
}

#[test]
fn what_is_selected_in_a_pane_is_copied_when_asked() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    native.send(FromNative::Copy);
    native.type_text("echo cop''ied\n");
    native.wait_text("copied");
    // Selected in copy mode, which copies nothing by itself.
    native.send(key("M-b"));
    native.send(key("["));
    for k in ["k", "0", "v", "$"] {
        native.send(key(k));
    }
    native.settle();
    assert_eq!(native.clipboard, Vec::<String>::new());
    native.send(FromNative::Copy);
    native.wait("the copy", |c| !c.clipboard.is_empty());
    assert_eq!(native.clipboard[0].trim(), "copied");
}

#[test]
fn a_panes_program_is_told_the_colors_a_native_client_draws_in() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 200, 30);
    native.wait_text("$");
    common::write_settings(&server.home, serde_json::json!({ "theme": "light" }));
    native.wait("a light screen", |c| c.screen.light);
    let script =
        r#"printf '\033]11;?\007'; IFS= read -rs -d $'\a' bg; echo "bg:${bg#*;}"; sleep 30"#;
    server.ok(&["new-tab", "-n", "ask", "--", "bash", "-c", script]);
    native.wait_text("bg:rgb:ffff/ffff/ffff");
    // A terminal beside it answers for itself, until it leaves.
    let mut client = server.attach(200, 30);
    client.wait_text("bg:");
    client.send(b"\x1b]11;rgb:fafa/f8f8/f0f0\x1b\\");
    let asked = |native: &mut NativeClient, name: &str, bg: &str| {
        let script = script.replace("bg:", &format!("{name}:"));
        server.ok(&["new-tab", "-n", name, "--", "bash", "-c", &script]);
        native.wait_text(&format!("{name}:rgb:{bg}"));
    };
    std::thread::sleep(Duration::from_millis(200) * common::patience());
    asked(&mut native, "both", "fafa/f8f8/f0f0");
    drop(client);
    native.wait("the terminal gone", |_| {
        server.list()["clients"].as_array().unwrap().len() == 1
    });
    asked(&mut native, "alone", "ffff/ffff/ffff");
}

#[test]
fn a_native_client_of_another_version_is_told_the_servers() {
    let server = TestServer::start();
    let mut native = NativeClient::attach_speaking(&server, 90, 24, VERSION + 1, true, false);
    native.wait("the end", |c| c.exit.is_some());
    assert_eq!(native.hellos, [VERSION]);
    let why = native.exit.clone().flatten().unwrap();
    assert!(why.contains(&format!("version {VERSION}")), "{why}");
    assert!(native.cells.is_empty(), "nothing was drawn for it");
}

#[test]
fn a_scroll_moves_the_panes_view_and_brings_the_rows_around_it() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    native.type_text("seq 1 200; echo do''ne\n");
    native.wait_text("done");
    let area = native.screen.panes[0].clone();
    assert!(area.scrolls);
    let pane = area.pane;
    let scroll = |rows| FromNative::Scroll { pane, rows };
    // The rows around the live view first, as a scroll begins.
    native.send(scroll(0));
    native.wait("the rows", |c| c.history.is_some());
    let live = native.history.clone().unwrap();
    assert_eq!(live.top + live.visible, live.total);
    assert_eq!(live.first, live.top - live.visible);
    native.send(scroll(7));
    native.wait("7 rows back", |c| {
        c.history.as_ref().is_some_and(|h| h.top == live.top - 7)
    });
    let back = native.history.clone().unwrap();
    // Each row is where it says: the numbers follow one another, and the
    // view's first row is the pane's on the screen.
    let mut cells = vec![vec![" ".to_string(); area.cols.into()]; back.given as usize];
    put(&mut cells, &back.rows, back.first);
    let rows: Vec<String> = cells
        .iter()
        .map(|r| r.concat().trim().to_string())
        .collect();
    let first: u32 = rows[0].parse().unwrap();
    for (i, row) in rows.iter().enumerate().take(back.visible as usize) {
        assert_eq!(row.parse::<u32>().unwrap(), first + i as u32);
    }
    let shown = &rows[(back.top - back.first) as usize + 1];
    native.wait("the view moved", |c| {
        let line = c.cells[usize::from(area.y) + 1][area.x.into()..].concat();
        line.split_whitespace().next() == Some(shown)
    });
    // The wheel moves the same view.
    native.send(FromNative::Mouse(Mouse {
        kind: MouseKind::Press,
        button: MouseButton::WheelUp,
        col: area.x + 1,
        row: area.y + 3,
        mods: Default::default(),
    }));
    native.wait("the wheel's rows", |c| {
        c.history.as_ref().is_some_and(|h| h.top < back.top)
    });
    // Brought back to its live rows by a key, it is told that too.
    native.type_text("q");
    native.wait("the live rows", |c| {
        c.history
            .as_ref()
            .is_some_and(|h| h.top + h.visible == h.total)
    });
    native.send(scroll(7));
    native.wait("7 rows back again", |c| {
        c.history.as_ref().is_some_and(|h| h.top == live.top - 7)
    });
    native.send(scroll(-1000));
    native.wait_text("done");
}

#[test]
fn a_panes_picture_reaches_a_native_client_as_pixels_once() {
    // Whatever is chosen for terminals.
    let server = TestServer::start_with_settings(r#"{"image_protocol": "kitty"}"#);
    let mut native = NativeClient::attach(&server, 100, 30);
    native.wait_text("$");
    let mut terminal = server.attach_as("xterm-ghostty", 100, 30);
    terminal.wait_text("$");
    let pane = first_pane(&server)["id"].as_str().unwrap().to_string();
    server.ok(&["set", "-t", &pane, "@allow_passthrough", "1"]);
    let (line, col) = server.show_picture(&mut terminal, &pane);
    native.wait("the picture", |c| {
        !c.screen.pictures.is_empty() && !c.pictures.is_empty()
    });
    let (key, width, height, pixels) = native.pictures[0].clone();
    assert_eq!((width, height, pixels.len()), (40, 40, 40 * 40 * 4));
    let png = image::open(server.dir.path().join("four.png")).unwrap();
    assert_eq!(pixels, png.to_rgba8().into_raw());
    let at = &native.screen.pictures[0];
    assert_eq!((at.key, at.x, at.y), (key, col as u16, line as u16));
    assert_eq!((at.cols, at.rows, at.of), (4, 2, (4, 2)));
    assert!(
        !native.lines().concat().contains('\u{10EEEE}'),
        "a placeholder"
    );
    // Given again, as Notes does, and shown to one attaching later.
    server.ok(&["send-keys", "-t", &pane, "-l", "clear"]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    native.wait("the picture gone", |c| c.screen.pictures.is_empty());
    let again = format!("cat {}", server.dir.path().join("picture.out").display());
    server.ok(&["send-keys", "-t", &pane, "-l", &again]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    native.wait("the picture again", |c| !c.screen.pictures.is_empty());
    native.settle();
    assert_eq!(native.screen.pictures[0].key, key);
    let sent = native.pictures.iter().filter(|p| p.0 == key).count();
    assert_eq!(sent, 1, "sent once");
    let mut later = NativeClient::attach(&server, 100, 30);
    later.wait("the picture for another", |c| {
        c.pictures.iter().any(|p| p.0 == key)
    });
}

#[test]
fn the_servers_own_pictures_reach_a_native_client_and_change_at_once() {
    let server = TestServer::start_with_settings(r#"{"sidebar": false}"#);
    let mut native = NativeClient::attach(&server, 164, 40);
    native.wait_text("$");
    // A box of its own kind, drawn as cells: autopilot's settings.
    let notes = server.home.join("Notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("Work.md"), "# Work\n\n- [ ] one\n").unwrap();
    native.wait("the commands", |c| !c.commands.is_empty());
    native.send(FromNative::Run("work-note-continuously".into()));
    // A switch is four cells by one, of the 10 by 20 pixels it said.
    let switch = |c: &NativeClient| {
        let shown = c.boxes.shown.iter().find_map(|b| match &b.what {
            What::Cells(cells) => Some(cells),
            _ => None,
        })?;
        let at = shown.pictures.iter().find(|p| p.of == (4, 1))?;
        let sent = c.pictures.iter().find(|p| p.0 == at.key)?;
        Some((at.stretched, sent.1, sent.2))
    };
    native.wait("a switch", |c| switch(c).is_some());
    assert_eq!(switch(&native), Some((true, 40, 20)));
}

/// What the desktop was asked to open.
fn desktop_log(server: &TestServer) -> String {
    std::fs::read_to_string(server.home.join("desktop-log")).unwrap_or_default()
}

fn wait_desktop(server: &TestServer, text: &str) {
    let deadline = common::deadline(Duration::from_secs(10));
    while !desktop_log(server).contains(text) {
        assert!(Instant::now() < deadline, "{}", desktop_log(server));
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_file_is_previewed_in_the_app_and_on_the_desktop_with_none_attached() {
    let server = TestServer::start();
    let file = |name: &str| {
        let file = server.dir.path().join(name);
        std::fs::write(&file, "not much of one").unwrap();
        file.to_string_lossy().into_owned()
    };
    let (clip, notes, broken) = (file("clip.mp4"), file("notes.docx"), file("broken.png"));
    let mut terminal = server.attach(100, 30);
    terminal.wait_text("$");
    server.ok(&["preview", &notes]);
    wait_desktop(&server, "notes.docx");
    if cfg!(target_os = "macos") {
        assert!(desktop_log(&server).contains("qlmanage.app"));
    }
    // An app from before it could show them is attached as none is.
    let mut old = NativeClient::attach_speaking(&server, 100, 30, VERSION, false, false);
    old.wait_text("$");
    server.ok(&["look", &clip]);
    wait_desktop(&server, "clip.mp4");

    let before = desktop_log(&server);
    let mut native = NativeClient::attach(&server, 100, 30);
    native.wait_text("$");
    server.ok(&["preview", &notes]);
    native.wait("the file", |c| c.previews == [[notes.as_str()]]);
    // A video, and a picture that can't be drawn, each as a copy named
    // after the tab; and what `picture` can't draw.
    server.ok(&["look", &clip]);
    native.wait("the video", |c| c.previews.len() == 2);
    assert!(native.previews[1][0].ends_with("tab-1 clip.mp4"));
    server.ok(&["picture", &broken]);
    native.wait("the picture", |c| c.previews.len() == 3);
    assert_eq!(native.previews[2], [broken.as_str()]);
    server.ok(&["look", "--before-after", &clip, &file("after.mp4")]);
    native.wait("both videos", |c| c.previews.len() == 4);
    assert_eq!(native.previews[3].len(), 2, "together");
    assert_eq!(desktop_log(&server), before, "nothing on the desktop");
    let (code, _, err) = server.run(&["preview", "/nowhere/a.mov"]);
    assert_eq!((code, err.contains("no file")), (1, true), "{err}");
}

#[test]
fn a_note_opened_by_its_path_shows_its_picture_in_the_apps_quick_look() {
    let notes = common::TempDir::new("sbn");
    let dir = notes.path().join("Mine");
    std::fs::create_dir_all(&dir).unwrap();
    let note = dir.join("Trip.md");
    std::fs::write(&note, "![map](map.png)\n").unwrap();
    let map = dir.join("map.png");
    std::fs::write(&map, "not much of one").unwrap();
    let server = TestServer::start_with_env_and_settings(
        &[("NOTES_DIR", &dir.to_string_lossy())],
        r#"{"server_images":false}"#,
    );
    let mut native = NativeClient::attach(&server, 140, 36);
    native.wait_text("$");
    // With the server's images off, a picture asked for goes there too.
    let shot = server.dir.path().join("shot.png");
    image::RgbaImage::new(4, 4).save(&shot).unwrap();
    let (_, said, _) = server.run(&["look", &shot.to_string_lossy()]);
    assert!(said.contains("Opening in the app's Quick Look"), "{said}");
    native.wait("the shot", |c| c.previews.len() == 1);
    native.previews.clear();
    let (code, _, err) = server.run(&["open-note", "/etc/passwd"]);
    assert_eq!((code, err.contains("no note")), (1, true), "{err}");
    // The workspace's window comes to the front for it, mission control's
    // left open.
    server.ok(&["press", "mission-control"]);
    native.wait("mission control", |c| c.mission.is_some());
    server.ok(&["open-note", &note.to_string_lossy()]);
    native.wait_text("map");
    native.wait("the workspace in front", |c| c.boxes.front == Window::Main);
    native.wait("Notes in front", |c| c.screen.title.contains("Notes"));
    native.settle();
    native.type_text("\n");
    native.wait("the picture", |c| !c.previews.is_empty());
    let shown = std::path::Path::new(&native.previews[0][0]);
    assert_eq!(shown.canonicalize().unwrap(), map.canonicalize().unwrap());
    assert_eq!(desktop_log(&server), "");

    let first = server.list()["sessions"][0]["tabs"][0]["id"].clone();
    native.send(FromNative::Front(Window::Mission));
    native.wait("mission control", |c| c.boxes.front == Window::Mission);
    server.ok(&["switch-client", "-a", "-t", first.as_str().unwrap()]);
    native.wait("the tab in front", |c| {
        c.boxes.front == Window::Main && c.screen.title.contains("home")
    });
    assert!(native.mission.is_some());
}

#[test]
fn spotlight_is_told_the_setting_and_the_tabs_changes_and_given_the_notes_while_on() {
    let notes = common::TempDir::new("sbn");
    let own = "<!-- note-id: n-0123456789ab -->";
    std::fs::write(
        notes.path().join("Plan.md"),
        format!("# The plan\n\nturnips\n\n{own}\n"),
    )
    .unwrap();
    let env = [("NOTES_DIR", &*notes.path().to_string_lossy())];
    let server = TestServer::start_with_env(&env);
    let mut native = NativeClient::attach(&server, 100, 30);
    native.wait("the setting", |c| c.spotlight == [false]);
    let (code, out, err) = server.run(&["notes-index"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("mac_spotlight"), "{err}");
    server.ok(&["new-tab", "-d", "-n", "quiet"]);

    common::write_settings(&server.home, serde_json::json!({ "mac_spotlight": true }));
    native.wait("it on", |c| c.spotlight == [false, true]);
    native.settle();
    assert_eq!(native.tabs_changed, 0);
    server.ok(&["new-tab", "-d", "-n", "planning"]);
    native.wait("the new tab", |c| c.tabs_changed > 0);
    let index: serde_json::Value = serde_json::from_str(&server.ok(&["notes-index"])).unwrap();
    assert_eq!(index["notes"][0]["title"], "The plan");
    assert!(
        index["notes"][0]["text"]
            .as_str()
            .unwrap()
            .contains("turnips")
    );
    assert!(!index.to_string().contains("n-0123456789ab"));

    common::write_settings(&server.home, serde_json::json!({}));
    native.wait("it off", |c| c.spotlight == [false, true, false]);
}

#[test]
fn a_native_client_is_still_sent_data_after_an_upgrade() {
    let (server, _bin) = TestServer::start_from_copy();
    let mut native = NativeClient::attach(&server, 100, 30);
    native.wait_text("$");
    let pane = first_pane(&server)["id"].as_str().unwrap().to_string();
    server.ok(&["set", "-t", &pane, "@allow_passthrough", "1"]);
    let mut terminal = server.attach_as("xterm-ghostty", 100, 30);
    terminal.wait_text("$");
    server.show_picture(&mut terminal, &pane);
    terminal.detach();
    native.wait("the picture", |c| !c.pictures.is_empty());
    native.settle();
    let sent = native.pictures.len();
    // Scrolled back, its pane is at its live rows in the new build.
    native.type_text("seq 80; echo all-pri''nted\n");
    native.wait_text("all-printed");
    let pane = native.screen.panes[0].pane;
    native.send(FromNative::Scroll { pane, rows: 7 });
    let live = |c: &NativeClient| c.history.as_ref().map(|h| h.top + h.visible == h.total);
    native.wait("the rows back", |c| live(c) == Some(false));
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    native.wait("the new build's word", |c| c.hellos.len() == 2);
    native.wait("the live rows", |c| live(c) == Some(true));
    native.type_text("echo aft''er\n");
    native.wait_text("after");
    native.settle();
    assert_eq!(native.pictures.len(), sent, "none is sent again");
}

#[cfg(feature = "browser")]
mod page {
    use super::*;
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};
    use switchboard::mux::proto::ToView;
    use tokio_tungstenite::tungstenite::{self, Message};

    /// Chrome's DevTools as far as a view needs them to open a page: each
    /// call it is sent kept (its method, and its address if it has one).
    fn stand_in_chrome(server: &TestServer) -> Arc<Mutex<Vec<(String, String)>>> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // As a Chrome running on the profile leaves it, so the view starts
        // none of its own.
        let profile = server.state.join("browser");
        std::fs::create_dir_all(&profile).unwrap();
        let active = format!("{port}\n/devtools/browser/1\n");
        std::fs::write(profile.join("DevToolsActivePort"), active).unwrap();
        // Found, so the view opens, and never run.
        for chrome in [
            "bin/google-chrome",
            "Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ] {
            let chrome = server.home.join(chrome);
            std::fs::create_dir_all(chrome.parent().unwrap()).unwrap();
            std::fs::write(&chrome, "#!/bin/sh\nexit 1\n").unwrap();
            std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let calls = Arc::new(Mutex::new(Vec::new()));
        let kept = calls.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let calls = kept.clone();
                // One that only looks whether it is there hangs up.
                std::thread::spawn(move || {
                    if let Ok(mut ws) = tungstenite::accept(stream) {
                        answer(&mut ws, &calls);
                    }
                });
            }
        });
        calls
    }

    fn answer<S: std::io::Read + Write>(
        ws: &mut tungstenite::WebSocket<S>,
        calls: &Mutex<Vec<(String, String)>>,
    ) {
        while let Ok(msg) = ws.read() {
            let Message::Text(text) = msg else { continue };
            let call: Value = serde_json::from_str(&text).unwrap();
            let method = call["method"].as_str().unwrap();
            let result = match method {
                "Target.getTargets" => json!({ "targetInfos": [] }),
                "Target.createTarget" => json!({ "targetId": "T" }),
                "Target.attachToTarget" => json!({ "sessionId": "S" }),
                _ => json!({}),
            };
            let url = call["params"]["url"].as_str().unwrap_or_default();
            if url.ends_with("/gone") {
                return;
            }
            calls.lock().unwrap().push((method.into(), url.into()));
            let mut answer = json!({ "id": call["id"], "result": result });
            if let Some(session) = call.get("sessionId") {
                answer["sessionId"] = session.clone();
            }
            if ws.send(Message::text(answer.to_string())).is_err() {
                return;
            }
            // Chrome says where the page went: one signed in elsewhere is
            // sent to sign in.
            if method == "Page.navigate" {
                let url = url.replace("/private", "/login");
                let went = json!({
                    "method": "Page.frameNavigated", "sessionId": "S",
                    "params": { "frame": { "id": "F", "url": url } },
                });
                let _ = ws.send(Message::text(went.to_string()));
            }
        }
    }

    /// Waits until Chrome was asked `method` with `url` more than `before`
    /// times.
    fn wait_call(
        calls: &Mutex<Vec<(String, String)>>,
        method: &str,
        url: &str,
        before: usize,
        server: &TestServer,
    ) {
        let deadline = common::deadline(Duration::from_secs(10));
        while count(calls, method, url) <= before {
            assert!(
                Instant::now() < deadline,
                "Chrome wasn't asked {method} {url}: {:?}\n{}",
                calls.lock().unwrap(),
                server.list()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn count(calls: &Mutex<Vec<(String, String)>>, method: &str, url: &str) -> usize {
        let calls = calls.lock().unwrap();
        calls
            .iter()
            .filter(|(m, u)| m == method && u == url)
            .count()
    }

    fn browse(server: &TestServer, url: &str) {
        let pane = first_pane(server)["id"].as_str().unwrap().to_string();
        let (code, out, err) = server.typed_in(&pane, &["browse-open", url]);
        assert_eq!(code, 0, "{out}{err}");
    }

    fn shown(client: &NativeClient) -> Option<&Page> {
        client.pages.get(&client.screen.tab?)?.as_ref()
    }

    #[test]
    fn a_tabs_page_is_a_native_clients_and_chromes_whichever_shows_it() {
        let server =
            TestServer::start_with_settings(r#"{"browser_view": true, "lone_pane_width": "100"}"#);
        let calls = stand_in_chrome(&server);
        let (first, second) = ("https://example.com/", "https://example.com/two");
        let mut terminal = server.attach_as("xterm-ghostty", 220, 40);
        terminal.wait_text("$");
        let mut native = NativeClient::attach(&server, 220, 40);
        native.wait_text("$");
        browse(&server, first);
        native.wait("the page", |c| shown(c).is_some_and(|p| p.address == first));
        // Its view is where the client is to lay the page.
        let view = shown(&native).unwrap().pane;
        native.wait("the view's place", |c| {
            c.screen.panes.iter().any(|p| p.pane == view)
        });
        // Both show it: Chrome runs, for the terminal.
        wait_call(&calls, "Page.navigate", first, 0, &server);
        assert_eq!(count(&calls, "Browser.close", ""), 0);
        // Its page is open there, not still loading.
        terminal.wait_text("example.com");

        // Opened again where it is, it is told again, which loads it again.
        native.settle();
        let told = native.pages_told;
        browse(&server, first);
        native.wait("the page again", |c| {
            c.pages_told > told && shown(c).is_some_and(|p| p.address == first)
        });
        wait_call(&calls, "Page.navigate", first, 1, &server);
        terminal.wait_text("example.com");
        native.settle();

        // Moved in the native client, it moves in Chrome.
        let tab = native.screen.tab.unwrap();
        let told = native.pages_told;
        let go = |address: &str| FromNative::Page {
            tab,
            address: address.into(),
        };
        // An address the view may not open first, which would show after.
        native.send(go("http://example.com/plain"));
        native.send(go("file:///etc/passwd"));
        native.send(go(second));
        wait_call(&calls, "Page.navigate", second, 0, &server);
        let said = server.ok(&["show", "-t", &tab.to_string(), "@tab_browse"]);
        assert_eq!(said.trim(), second);
        for refused in ["http://example.com/plain", "file:///etc/passwd"] {
            assert_eq!(count(&calls, "Page.navigate", refused), 0, "{refused}");
        }
        native.settle();
        assert_eq!(native.pages_told, told, "it isn't told its own move");
        // Moved elsewhere, it is told.
        server.ok(&["set", "-t", &tab.to_string(), "@tab_browse", first]);
        native.wait("the move", |c| shown(c).is_some_and(|p| p.address == first));
        native.send(go(second));
        wait_call(&calls, "Page.navigate", second, 1, &server);

        // Typed in its address bar, words are searched for and it is told
        // where to go, there already or not.
        let found = "https://duckduckgo.com/?q=two+words";
        for _ in 0..2 {
            native.settle();
            let told = native.pages_told;
            native.send(FromNative::Go {
                tab,
                typed: "two words".into(),
            });
            native.wait("the search", |c| {
                c.pages_told > told && shown(c).is_some_and(|p| p.address == found)
            });
        }

        // Where Chrome is sent from there isn't where the client goes.
        let private = "https://example.com/private";
        native.settle();
        let told = native.pages_told;
        native.send(go(private));
        terminal.wait_text("example.com/login");
        native.settle();
        assert_eq!(native.pages_told, told, "Chrome's redirect led");
        let said = server.ok(&["show", "-t", &tab.to_string(), "@tab_browse"]);
        assert_eq!(said.trim(), private);

        // An address the view may not open, set by a command, is no page.
        let tab_named = tab.to_string();
        let set = |to: &str| server.ok(&["set", "-t", &tab_named, "@tab_browse", to]);
        set("file:///etc/passwd");
        native.wait("no page", |c| shown(c).is_none());
        set(private);
        native.wait("the page", |c| shown(c).is_some());

        // The terminal gone, Chrome closes; one attaching starts it again
        // on the page it was left at.
        let closed = count(&calls, "Browser.close", "");
        terminal.detach();
        wait_call(&calls, "Browser.close", "", closed, &server);
        let third = "https://example.com/three";
        native.send(go(third));
        native.settle();
        assert_eq!(count(&calls, "Page.navigate", third), 0, "Chrome is closed");
        let mut terminal = server.attach_as("xterm-ghostty", 220, 40);
        terminal.wait_text("$");
        wait_call(&calls, "Page.navigate", third, 0, &server);
    }

    /// Chrome may still be opening the page before as an app moves it, and
    /// say so late.
    #[test]
    fn a_page_chrome_opened_before_an_apps_move_doesnt_undo_it() {
        let server =
            TestServer::start_with_settings(r#"{"browser_view": true, "lone_pane_width": "100"}"#);
        let _calls = stand_in_chrome(&server);
        let mut native = NativeClient::attach(&server, 220, 40);
        native.wait_text("$");
        browse(&server, "https://example.com/");
        native.wait("the page", |c| shown(c).is_some());
        native.wait_text("example.com");
        let tab = native.screen.tab.unwrap();
        // The view's part taken by the test.
        let view = shown(&native).unwrap().pane.to_string();
        let mut frames = common::open_frames_saying(&server, &view, Some(true));
        frames
            .set_read_timeout(Some(common::patience() * Duration::from_secs(10)))
            .unwrap();
        let told = |want: ToView| {
            loop {
                match proto::read_server(&mut frames.try_clone().unwrap()) {
                    Ok(Some(ServerMsg::View(said))) if said == want => return,
                    Ok(Some(ServerMsg::View(_))) => {}
                    other => panic!("not told {want:?}: {other:?}"),
                }
            }
        };
        told(ToView::At("https://example.com/".into()));
        let moved = "https://example.com/moved";
        native.send(FromNative::Page {
            tab,
            address: moved.into(),
        });
        told(ToView::Go(moved.into(), 1));
        let mut went = |address: &str, moves| {
            let address = address.into();
            let went = ClientMsg::Went { address, moves };
            frames.write_all(&proto::encode_client(&went)).unwrap();
        };
        let named = tab.to_string();
        let page = || server.ok(&["show", "-t", &named, "@tab_browse"]);
        // The late word first, dropped, then one the server takes.
        went("https://example.com/late", 0);
        native.settle();
        assert_eq!(page().trim(), moved);
        went("https://example.com/next", 1);
        native.wait("the next page", |c| {
            shown(c).is_some_and(|p| p.address.ends_with("/next"))
        });
        assert_eq!(page().trim(), "https://example.com/next");
        // Its tab closed from behind another, its page is over.
        server.ok(&["new-tab"]);
        native.wait("another tab", |c| c.screen.tab.is_some_and(|t| t != tab));
        assert!(native.pages[&tab].is_some());
        server.ok(&["kill-tab", "-t", &named]);
        native.wait("no page", |c| c.pages[&tab].is_none());
    }

    #[test]
    fn a_page_stays_up_as_a_key_reaches_its_pane_with_no_chrome() {
        for images in [true, false] {
            // No view finds a Chrome in the demo.
            let server = TestServer::start_with_env_and_settings(
                &[("SWITCHBOARD_DEMO", "1")],
                &format!(
                    r#"{{"browser_view": true, "lone_pane_width": "100", "server_images": {images}}}"#
                ),
            );
            let mut native = NativeClient::attach(&server, 220, 40);
            native.wait_text("$");
            browse(&server, "https://example.com/");
            native.wait("the page", |c| shown(c).is_some());
            native.wait_text("example.com");
            native.settle();
            let view = shown(&native).unwrap().pane;
            server.ok(&["send-keys", "-t", &view.to_string(), "M-z"]);
            std::thread::sleep(Duration::from_millis(700) * common::patience());
            native.settle();
            assert!(shown(&native).is_some_and(|p| p.pane == view), "closed");
            // A terminal in its place is told what it lacks, and leaves it
            // up for the app again.
            let mut terminal = server.attach_as("xterm-ghostty", 220, 40);
            if images {
                terminal.wait_text("needs Google Chrome");
            }
            terminal.detach();
            server.ok(&["send-keys", "-t", &view.to_string(), "M-z"]);
            std::thread::sleep(Duration::from_millis(700) * common::patience());
            native.settle();
            assert!(shown(&native).is_some_and(|p| p.pane == view), "closed");
        }
    }

    #[test]
    fn a_page_opened_in_a_tab_behind_starts_no_chrome_for_the_app() {
        let server =
            TestServer::start_with_settings(r#"{"browser_view": true, "lone_pane_width": "100"}"#);
        let calls = stand_in_chrome(&server);
        let mut native = NativeClient::attach(&server, 220, 40);
        native.wait_text("$");
        let tab = native.screen.tab.unwrap();
        let pane = first_pane(&server)["id"].as_str().unwrap().to_string();
        server.ok(&["new-tab"]);
        native.wait("another tab", |c| c.screen.tab.is_some_and(|t| t != tab));
        let (code, out, err) = server.typed_in(&pane, &["browse-open", "https://example.com/"]);
        assert_eq!(code, 0, "{out}{err}");
        std::thread::sleep(Duration::from_millis(1500) * common::patience());
        server.ok(&["select-tab", "-t", &tab.to_string()]);
        native.wait("the page", |c| shown(c).is_some());
        native.settle();
        assert_eq!(*calls.lock().unwrap(), []);
    }

    #[test]
    fn a_page_closes_by_its_button_with_extended_keys_off() {
        let server = TestServer::start_with_settings(
            r#"{"browser_view": true, "lone_pane_width": "100", "extended_keys": false}"#,
        );
        stand_in_chrome(&server);
        let mut native = NativeClient::attach(&server, 220, 40);
        native.wait_text("$");
        browse(&server, "https://example.com/");
        native.wait("the page", |c| shown(c).is_some());
        native.send(FromNative::Shut(native.screen.tab.unwrap()));
        native.wait("no page", |c| shown(c).is_none());
        native.wait("its pane alone", |c| c.screen.panes.len() == 1);
    }

    #[test]
    fn a_view_opened_for_a_native_client_alone_starts_no_chrome() {
        let server =
            TestServer::start_with_settings(r#"{"browser_view": true, "lone_pane_width": "100"}"#);
        let calls = stand_in_chrome(&server);
        let mut native = NativeClient::attach(&server, 220, 40);
        native.wait_text("$");
        browse(&server, "https://example.com/");
        native.wait("the page", |c| shown(c).is_some());
        // Its address bar says where it is, not that it is loading.
        native.wait_text("example.com");
        native.settle();
        assert!(!native.lines().concat().contains("Loading"));
        // The app's request, which no Chrome counts, is.
        let counted = |host: &str| {
            let line = format!("\t{host}\t");
            std::fs::read_dir(server.state.join("requests"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .map(|day| day.lines().filter(|l| l.contains(&line)).count())
                .sum::<usize>()
        };
        native.wait("the page counted", |_| counted("example.com") == 1);
        // One typed in its address bar is counted once too.
        let tab = native.screen.tab.unwrap();
        let typed = "https://example.org/".into();
        native.send(FromNative::Go { tab, typed });
        native.wait("that page counted", |_| counted("example.org") > 0);
        native.settle();
        std::thread::sleep(Duration::from_millis(300) * common::patience());
        assert_eq!(counted("example.org"), 1);
        // Behind another tab, an upgrade starts none either.
        server.ok(&["new-tab"]);
        native.wait("another tab", |c| shown(c).is_none());
        let (code, out, err) = server.run(&["upgrade"]);
        assert_eq!(code, 0, "{out}{err}");
        native.wait("the new build's word", |c| c.hellos.len() == 2);
        // The view connects again a second on, and hears of a move made
        // before then.
        let moved = "https://example.com/moved";
        let address = moved.into();
        native.send(FromNative::Page { tab, address });
        std::thread::sleep(Duration::from_millis(2500) * common::patience());
        assert_eq!(*calls.lock().unwrap(), []);
        server.ok(&["select-tab", "-t", &tab.to_string()]);
        native.wait("the page again", |c| shown(c).is_some());
        native.settle();
        assert_eq!(*calls.lock().unwrap(), []);
        let mut terminal = server.attach_as("xterm-ghostty", 220, 40);
        terminal.wait_text("$");
        wait_call(&calls, "Page.navigate", moved, 0, &server);
        assert_eq!(count(&calls, "Page.navigate", "https://example.com/"), 0);
        terminal.detach();
        wait_call(&calls, "Browser.close", "", 0, &server);
        // A Chrome that doesn't start as a terminal attaches is said, and
        // tried again as the page next moves.
        // It fails on a profile that is no folder, before any Chrome is
        // run: this computer's own would be, found before a stand-in's.
        let (profile, away) = (server.state.join("browser"), server.state.join("away"));
        std::fs::rename(&profile, &away).unwrap();
        std::fs::write(&profile, "").unwrap();
        let mut terminal = server.attach_as("xterm-ghostty", 220, 40);
        terminal.wait_text("Couldn't make");
        std::fs::remove_file(&profile).unwrap();
        std::fs::rename(&away, &profile).unwrap();
        let view = shown(&native).unwrap().pane.to_string();
        server.ok(&["select-pane", "-t", &view]);
        let before = count(&calls, "Page.navigate", moved);
        terminal.send(b"r");
        wait_call(&calls, "Page.navigate", moved, before, &server);
        // So is one that goes while the page is open.
        native.send(FromNative::Page {
            tab,
            address: "https://example.com/gone".into(),
        });
        terminal.wait_text("Chrome stopped answering");
        let address = "https://example.com/again";
        native.send(FromNative::Page {
            tab,
            address: address.into(),
        });
        wait_call(&calls, "Page.navigate", address, 0, &server);
    }
}

#[test]
fn a_note_opened_as_notes_comes_back_with_the_server_opens_in_that_tab() {
    let notes = common::TempDir::new("sbr");
    let dir = notes.path().to_path_buf();
    for name in ["First", "Second"] {
        std::fs::write(dir.join(name).with_extension("md"), format!("# {name}\n")).unwrap();
    }
    let mut server = TestServer::start_with_env_and_settings(
        &[("NOTES_DIR", &dir.to_string_lossy())],
        r#"{"auto_restore":true}"#,
    );
    let mut native = NativeClient::attach(&server, 140, 36);
    native.wait_text("$");
    server.ok(&["open-note", &dir.join("First.md").to_string_lossy()]);
    native.wait("the note", |c| c.screen.title.contains("Notes"));
    native.wait_text("First");
    let tabs = |server: &TestServer| server.list()["sessions"][0]["tabs"].clone();
    let before = tabs(&server).as_array().unwrap().len();
    server.ok(&["save"]);
    drop(native);
    server.restart();

    let mut native = NativeClient::attach(&server, 140, 36);
    native.wait("a screen", |c| !c.screen.title.is_empty());
    let note = dir.join("Second.md").to_string_lossy().into_owned();
    let mut waited = 0;
    let until = common::deadline(Duration::from_secs(30));
    while server.ok(&["open-note", &note]) == "starting\n" {
        assert!(std::time::Instant::now() < until, "Notes never started");
        waited += 1;
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(waited > 0, "asked before Notes had started");
    native.wait("the note", |c| {
        c.lines().iter().filter(|l| l.contains("Second")).count() > 1
    });
    assert_eq!(tabs(&server).as_array().unwrap().len(), before);
}
