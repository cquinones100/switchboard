//! A native client (src/mux/native), standing in for the macOS app: attached
//! beside a terminal on its native connection, told there what its own keys
//! do, and drawing the tab and the panes it chose itself from the core
//! protocol's. It is handed over by an upgrade.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::common::{self, TestClient, TestServer};
use switchboard::mux::input::Key;
use switchboard::mux::native::VERSION;
use switchboard::mux::native::wire::{
    AppView, Boxes, Command, Data, FromNative, Keys, Look, Meta, Mission, Notice, On, Place,
    ToNative, ViewSaid, Viewed, Viewing, Waiting, What, Window,
};
use switchboard::mux::proto::{self, ClientMsg, ServerMsg};
use switchboard::mux::{Direction, PaneId, TabId};
use switchboard_protocol::action::{Outcome, Target};
use switchboard_protocol::frontend::{Frontend, FrontendMessage, Hello, Looking, OnScreen, Wanted};
use switchboard_protocol::grid::{self, Grid};
use switchboard_protocol::server::{Change, Reply, ServerMessage};
use switchboard_protocol::state::{self, Holds, Part};
use switchboard_protocol::{self as core, RequestId, TAG};
use switchboard_ui::describe::Described;

use crate::common::frontend::TestFrontend;

/// What came on either of its connections.
enum Came {
    Native(ServerMsg),
    Core(ServerMessage),
}

pub struct NativeClient {
    stream: UnixStream,
    core: UnixStream,
    /// The core connection's last receive end, for one opened again.
    tx: mpsc::Sender<Came>,
    rx: mpsc::Receiver<Came>,
    cols: u16,
    rows: u16,
    /// Its tab in front and the pane with the keys, and the panes of each
    /// tab it has shown, left to right.
    pub tab: Option<TabId>,
    pub pane: Option<PaneId>,
    /// The tabs it had in front before, the last one last.
    before: Vec<TabId>,
    arranged: BTreeMap<TabId, Vec<PaneId>>,
    /// The pane each tool shown stands in for.
    instead: HashMap<PaneId, PaneId>,
    /// What it was told of before the core protocol said it is there.
    awaited: HashSet<PaneId>,
    awaited_tab: Option<TabId>,
    pub tabs: Vec<state::Tab>,
    panes: Vec<state::Pane>,
    pub grids: HashMap<PaneId, Grid>,
    said: Option<(On, Vec<PaneId>)>,
    /// Whether the app is in front of the others.
    has_focus: bool,
    /// Whether its own mission control is what has the keys.
    in_own_views: bool,
    asked: u64,
    replies: HashMap<u64, Reply>,
    pub look: Option<Look>,
    /// The commands it was left to do itself, by their names.
    pub told_to: Vec<String>,
    loads: Vec<PaneId>,
    pub finds: Vec<(PaneId, String)>,
    pub notices: Vec<Notice>,
    pub waiting: Option<Waiting>,
    pub hellos: Vec<u32>,
    /// Each picture sent, by its key, in order.
    pub pictures: Vec<(u64, u32, u32, Vec<u8>)>,
    /// Each PDF sent, by its key.
    pub pdfs: Vec<(u64, Vec<u8>)>,
    pub boxes: Boxes,
    pub mission: Option<Box<Mission>>,
    keys: Option<Keys>,
    pub commands: Vec<Command>,
    /// How many times it was told to open its palette.
    pub palettes: usize,
    clipboard: Vec<String>,
    exit: Option<Option<String>>,
    /// The files it was asked to show in Quick Look.
    pub previews: Vec<Vec<String>>,
    /// Whether Spotlight's index is to be kept, each time it was said, and
    /// how many times the tabs were said to change.
    /// Where it was told to go.
    pub gone_to: Vec<On>,
    spotlight: Vec<bool>,
    tabs_changed: usize,
    /// The views it was told to open its own mission control on, in order, and how
    /// many times to close it.
    pub opened: Vec<Viewing>,
    pub closed: usize,
    /// Each view of its own it was told to open or close, and what one was
    /// told to do.
    pub views: Vec<Option<Viewed>>,
    /// The one open in each tab.
    open: BTreeMap<TabId, AppView>,
    /// Whether each covers its pane, as it said, which it says again when it
    /// is told otherwise, as the app does.
    stood: HashMap<TabId, bool>,
    pub view_runs: Vec<String>,
    pub view_pictures: Vec<(String, u64)>,
}

fn core_message(from: &mut UnixStream) -> Option<ServerMessage> {
    let mut header = [0; 5];
    from.read_exact(&mut header).ok()?;
    assert_eq!(header[0], TAG);
    let length = u32::from_be_bytes(header[1..].try_into().unwrap());
    let mut payload = vec![0; length as usize];
    from.read_exact(&mut payload).ok()?;
    Some(serde_json::from_slice(&payload).unwrap())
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
        let to = tx.clone();
        std::thread::spawn(move || {
            while let Ok(Some(msg)) = proto::read_server(&mut reader) {
                if to.send(Came::Native(msg)).is_err() {
                    return;
                }
            }
        });
        let core = UnixStream::connect(server.socket()).expect("the server answers");
        let mut client = NativeClient {
            stream,
            core,
            tx,
            rx,
            cols,
            rows,
            tab: None,
            pane: None,
            before: Vec::new(),
            arranged: BTreeMap::new(),
            instead: HashMap::new(),
            awaited: HashSet::new(),
            awaited_tab: None,
            tabs: Vec::new(),
            panes: Vec::new(),
            grids: HashMap::new(),
            said: None,
            has_focus: false,
            in_own_views: false,
            asked: 0,
            replies: HashMap::new(),
            look: None,
            told_to: Vec::new(),
            loads: Vec::new(),
            finds: Vec::new(),
            notices: Vec::new(),
            waiting: None,
            hellos: Vec::new(),
            pictures: Vec::new(),
            pdfs: Vec::new(),
            boxes: Boxes::default(),
            mission: None,
            keys: None,
            commands: Vec::new(),
            palettes: 0,
            clipboard: Vec::new(),
            exit: None,
            previews: Vec::new(),
            gone_to: Vec::new(),
            spotlight: Vec::new(),
            tabs_changed: 0,
            opened: Vec::new(),
            closed: 0,
            views: Vec::new(),
            open: BTreeMap::new(),
            stood: HashMap::new(),
            view_runs: Vec::new(),
            view_pictures: Vec::new(),
        };
        client.greet_core();
        if version == VERSION {
            client.wait("its tab", |c| c.exit.is_some() || c.pane.is_some());
        }
        client
    }

    fn greet_core(&mut self) {
        let mut reader = self.core.try_clone().unwrap();
        let to = self.tx.clone();
        std::thread::spawn(move || {
            while let Some(msg) = core_message(&mut reader) {
                if to.send(Came::Core(msg)).is_err() {
                    return;
                }
            }
        });
        self.say(&FrontendMessage::Hello(Hello {
            frontend: Frontend::Mac,
            version: core::VERSION,
            parts: self.follows(),
            last: None,
        }));
    }

    pub fn say(&mut self, message: &FrontendMessage) {
        let payload = serde_json::to_vec(message).unwrap();
        let length = u32::try_from(payload.len()).unwrap().to_be_bytes();
        let frame = [&[TAG][..], &length, &payload].concat();
        // One of a server gone is found out by what is waited for.
        let _ = self.core.write_all(&frame);
    }

    pub fn send(&mut self, sent: FromNative) {
        let was = (self.has_focus, self.in_own_views);
        match &sent {
            FromNative::Focus(has) => self.has_focus = *has,
            FromNative::Viewing(now) => self.in_own_views = now.is_some(),
            _ => {}
        }
        let msg = proto::encode_client(&ClientMsg::Native(sent));
        self.stream.write_all(&msg).unwrap();
        if was != (self.has_focus, self.in_own_views) {
            self.looks();
        }
    }

    pub fn on(&self) -> Option<On> {
        let tab = self.tab?;
        let pane = self.pane;
        Some(On { tab, pane })
    }

    /// A key by its notation, for what has the keys.
    pub fn key(&mut self, notation: &str) {
        let key = Key::parse(notation).unwrap_or_else(|| panic!("no key {notation}"));
        self.send(FromNative::Key { on: self.on(), key });
    }

    pub fn program_key(&mut self, notation: &str) {
        let key = Key::parse(notation).unwrap();
        self.send(FromNative::Program { on: self.on(), key });
    }

    pub fn run(&mut self, name: &str) {
        let name = name.into();
        self.send(FromNative::Run {
            on: self.on(),
            name,
        });
    }

    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            match c {
                '\n' => self.key("Enter"),
                ' ' => self.key("Space"),
                c => self.key(&c.to_string()),
            }
        }
    }

    /// Asks something once, and waits for the answer.
    pub fn ask(&mut self, wanted: Wanted) -> Reply {
        self.asked += 1;
        let asked = self.asked;
        let request = RequestId(asked);
        self.say(&FrontendMessage::Ask { request, wanted });
        self.wait("a reply", |c| c.replies.contains_key(&asked));
        self.replies.remove(&asked).unwrap()
    }

    /// Runs one of the core protocol's actions on a pane.
    #[cfg(feature = "browser")]
    fn act_on(&mut self, action: &str, pane: PaneId, given: &[(&str, &str)]) {
        self.asked += 1;
        let given = given
            .iter()
            .map(|(k, v)| (k.to_string(), vec![v.to_string()]));
        self.say(&FrontendMessage::Run(switchboard_protocol::frontend::Run {
            request: RequestId(self.asked),
            action: action.into(),
            on: switchboard_protocol::action::Target::Pane {
                pane: core::PaneId(pane.0),
            },
            given: given.collect(),
        }));
    }

    /// Says its web view of its tab's page went to `address`.
    #[cfg(feature = "browser")]
    fn went(&mut self, address: &str) {
        let (pane, _) = self.page().expect("a page");
        self.say(&FrontendMessage::Page {
            pane: Some(core::PaneId(pane.0)),
            address: address.into(),
        });
    }

    fn follows(&self) -> Vec<Part> {
        let grids = self.shown().into_iter().map(|p| Part::Grid {
            pane: core::PaneId(p.0),
        });
        [Part::Tabs, Part::Panes].into_iter().chain(grids).collect()
    }

    /// The view of its own open in its tab.
    #[cfg(feature = "net")]
    pub fn view(&self) -> Option<&AppView> {
        self.open.get(&self.tab?)
    }

    /// Whether that one has the keys.
    #[cfg(feature = "net")]
    pub fn view_has_keys(&self) -> bool {
        self.view()
            .is_some_and(|v| v.keys && self.pane == Some(v.over))
    }

    /// Closes that view itself.
    #[cfg(feature = "net")]
    pub fn close_view(&mut self) {
        let tab = self.tab.unwrap();
        self.open.remove(&tab);
        let said = ViewSaid::Closed;
        self.send(FromNative::View { tab, said });
    }

    /// Covers its pane with that view or not, and gives it the keys or not,
    /// as the app does by the window's room and where the keys go.
    #[cfg(feature = "net")]
    pub fn stand(&mut self, covers: bool, keys: bool) {
        let tab = self.tab.unwrap();
        let view = self.open.get_mut(&tab).expect("a view");
        (view.covers, view.keys) = (covers, keys);
        self.stood.insert(tab, covers);
        let said = ViewSaid::Stands { covers, keys };
        self.send(FromNative::View { tab, said });
    }

    /// The panes on its screen.
    pub fn shown(&self) -> Vec<PaneId> {
        let shown = self.tab.and_then(|t| self.arranged.get(&t));
        shown.cloned().unwrap_or_default()
    }

    pub fn has(&self, pane: PaneId) -> bool {
        self.panes.iter().any(|p| p.id.0 == pane.0)
    }

    /// Every pane of its tab, on its screen or not.
    pub fn listed(&self) -> Vec<PaneId> {
        let tab = self.tab.map(|t| t.0);
        let own = self.panes.iter().filter(|p| Some(p.tab.0) == tab);
        own.map(|p| PaneId(p.id.0)).collect()
    }

    /// Its tab's name.
    pub fn title(&self) -> String {
        let own = |t: &&state::Tab| Some(t.id.0) == self.tab.map(|t| t.0);
        let tab = self.tabs.iter().find(own);
        tab.map(|t| t.name.clone()).unwrap_or_default()
    }

    pub fn light(&self) -> bool {
        self.look.as_ref().is_some_and(|l| l.light)
    }

    /// Whether the pane with the keys takes easy mode's.
    fn easy(&self) -> bool {
        let look = self.look.as_ref();
        look.is_some_and(|l| self.pane.is_some_and(|p| l.easy.contains(&p)))
    }

    /// The page of its tab, and the pane it is over.
    #[cfg(feature = "browser")]
    fn page(&self) -> Option<(PaneId, String)> {
        let own = self.listed();
        let mut pages = self.panes.iter().filter(|p| own.contains(&PaneId(p.id.0)));
        pages.find_map(|p| Some((PaneId(p.id.0), p.page.clone()?)))
    }

    /// Goes to a tab itself, as a click in its list does.
    pub fn go(&mut self, tab: TabId) {
        self.wait("the tab", |c| c.tabs.iter().any(|t| t.id.0 == tab.0));
        (self.tab, self.pane) = (Some(tab), None);
        self.arrange();
    }

    /// Gives a pane the keys itself, put on the screen if it isn't.
    pub fn focus(&mut self, pane: PaneId) {
        let tab = self.tab.unwrap();
        let shown = self.arranged.entry(tab).or_default();
        let instead = &mut self.instead;
        if shown.contains(&pane) {
            // There already, beside a tool in its place or not.
        } else if let Some(tool) = shown.iter_mut().find(|p| instead.get(p) == Some(&pane)) {
            instead.remove(tool);
            *tool = pane;
        } else {
            shown.push(pane);
        }
        self.pane = Some(pane);
        self.arrange();
    }

    /// Holds its screen to the tabs and panes there are, and says it where it
    /// changed.
    fn arrange(&mut self) {
        let is_there = |t: TabId| self.tabs.iter().any(|tab| tab.id.0 == t.0);
        if let Some(tab) = self.awaited_tab.filter(|t| is_there(*t)) {
            self.awaited_tab = None;
            self.tab = Some(tab);
        }
        if self.awaited_tab.is_none() && !self.tab.is_some_and(is_there) {
            let first = self.tabs.first().map(|t| TabId(t.id.0));
            let last = self.before.iter().rfind(|t| is_there(**t)).copied();
            (self.tab, self.pane) = (last.or(first), None);
        }
        let Some(tab) = self.tab else {
            return;
        };
        let there: Vec<PaneId> = self.panes.iter().map(|p| PaneId(p.id.0)).collect();
        self.awaited.retain(|p| !there.contains(p));
        let gone = |p: &PaneId| !there.contains(p) && !self.awaited.contains(p);
        for shown in self.arranged.values_mut() {
            for pane in shown.iter_mut().filter(|p| gone(p)) {
                if let Some(back) = self.instead.remove(pane) {
                    *pane = back;
                }
            }
            shown.retain(|p| !gone(p));
        }
        let own = self.panes.iter().filter(|p| p.tab.0 == tab.0);
        let first = own.clone().find(|p| p.runs_claude).or(own.clone().next());
        let first = first.map(|p| PaneId(p.id.0));
        let shown = self.arranged.entry(tab).or_default();
        if shown.is_empty() {
            shown.extend(first);
        }
        if !self.pane.is_some_and(|p| shown.contains(&p)) {
            self.pane = shown.first().copied();
        }
        let (shown, pane) = (shown.clone(), self.pane);
        let now = (On { tab, pane }, shown.clone());
        if pane.is_none() || self.said.as_ref() == Some(&now) {
            return;
        }
        self.said = Some(now);
        self.before.retain(|t| *t != tab);
        self.before.push(tab);
        self.send(FromNative::Here(On { tab, pane }));
        let parts = self.follows();
        self.asked += 1;
        let request = RequestId(self.asked);
        self.say(&FrontendMessage::Follow { request, parts });
        self.looks();
    }

    /// Says what is on its screen, each pane at its share of the columns.
    fn looks(&mut self) {
        let shown = self.shown();
        if shown.is_empty() {
            return;
        }
        let cols = self.cols / shown.len() as u16;
        let rows = self.rows;
        let panes = shown.iter().map(|p| OnScreen {
            pane: core::PaneId(p.0),
            cols,
            rows,
        });
        self.say(&FrontendMessage::Looking(Looking {
            tab: self.tab.map(|t| core::TabId(t.0)),
            focused: self.has_focus && !self.in_own_views && self.boxes.front == Window::Main,
            panes: panes.collect(),
        }));
    }

    fn take_core(&mut self, msg: ServerMessage) {
        match msg {
            ServerMessage::State { parts, .. } => {
                for part in parts {
                    match part {
                        Holds::Tabs { tabs, .. } => self.tabs = tabs,
                        Holds::Panes { panes } => self.panes = panes,
                        Holds::Grid { grid } => {
                            self.grids.insert(PaneId(grid.pane.0), grid);
                        }
                        _ => {}
                    }
                }
            }
            ServerMessage::Changed { to, .. } => match *to {
                Change::Tab { tab } => match self.tabs.iter_mut().find(|t| t.id == tab.id) {
                    Some(t) => *t = tab,
                    None => self.tabs.push(tab),
                },
                Change::TabGone { tab } => self.tabs.retain(|t| t.id != tab),
                Change::Pane { pane } => match self.panes.iter_mut().find(|p| p.id == pane.id) {
                    Some(p) => *p = pane,
                    None => self.panes.push(pane),
                },
                Change::PaneGone { pane } => self.panes.retain(|p| p.id != pane),
                Change::Grid { grid: change } => {
                    if let Some(g) = self.grids.get_mut(&PaneId(change.pane.0)) {
                        for line in change.lines {
                            g.lines.retain(|l| l.row != line.row);
                            g.lines.push(line);
                        }
                        (g.cursor, g.pictures) = (change.cursor, change.pictures);
                        (g.takes_mouse, g.history) = (change.takes_mouse, change.history);
                        g.wheel_as_arrows = change.wheel_as_arrows;
                    }
                }
                Change::Whole {
                    part: Holds::Grid { grid },
                } => {
                    self.grids.insert(PaneId(grid.pane.0), grid);
                }
                _ => {}
            },
            ServerMessage::Reply { request, reply } => {
                self.replies.insert(request.0, reply);
            }
            _ => {}
        }
        self.arrange();
    }

    fn take(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Native(ToNative::Hello { version }) => {
                self.hellos.push(version);
                // A new build has the core connection still, and is told
                // again what is in front.
                if self.hellos.len() > 1
                    && let Some(on) = self.on()
                {
                    self.send(FromNative::Here(on));
                }
            }
            ServerMsg::Native(ToNative::Go { tab, pane }) => {
                self.gone_to.push(On { tab, pane });
                if self.tab != Some(tab) {
                    (self.tab, self.pane) = (Some(tab), None);
                    self.awaited_tab = Some(tab);
                }
                if let Some(pane) = pane {
                    if !self.has(pane) {
                        self.awaited.insert(pane);
                    }
                    self.focus(pane);
                }
                self.arrange();
            }
            ServerMsg::Native(ToNative::Show { tab, pane, place }) => {
                if !self.has(pane) {
                    self.awaited.insert(pane);
                }
                let shown = self.arranged.entry(tab).or_default();
                // One it put back itself as the tool closed is there already.
                if shown.contains(&pane) {
                    return;
                }
                let (Place::Beside { of, .. } | Place::Instead { of }) = place;
                // A tab never shown has its own pane there first.
                if shown.is_empty() {
                    shown.push(of);
                    self.awaited.insert(of);
                }
                let at = shown.iter().position(|p| *p == of);
                let at = at.unwrap_or(shown.len());
                match place {
                    Place::Beside { side, .. } => {
                        let before = matches!(side, Direction::Left | Direction::Up);
                        shown.insert((at + usize::from(!before)).min(shown.len()), pane);
                    }
                    Place::Instead { .. } => {
                        shown.splice(at..(at + 1).min(shown.len()), [pane]);
                        self.instead.insert(pane, of);
                    }
                }
                self.arrange();
            }
            ServerMsg::Native(ToNative::Do(name)) => self.told_to.push(name),
            ServerMsg::Native(ToNative::Look(look)) => self.look = Some(look),
            ServerMsg::Native(ToNative::Find { pane, words }) => self.finds.push((pane, words)),
            ServerMsg::Native(ToNative::Load(pane)) => self.loads.push(pane),
            ServerMsg::Native(ToNative::Keys(keys)) => self.keys = Some(keys),
            ServerMsg::Native(ToNative::Commands(list)) => self.commands = list,
            ServerMsg::Native(ToNative::Palette {}) => self.palettes += 1,
            ServerMsg::Native(ToNative::Clipboard(text)) => self.clipboard.push(text),
            ServerMsg::Native(ToNative::Notice(notice)) => self.notices.push(notice),
            ServerMsg::Native(ToNative::Waiting(waiting)) => self.waiting = Some(waiting),
            ServerMsg::Native(ToNative::Preview { files }) => self.previews.push(files),
            ServerMsg::Native(ToNative::Spotlight { on }) => self.spotlight.push(on),
            ServerMsg::Native(ToNative::TabsChanged {}) => self.tabs_changed += 1,
            ServerMsg::Native(ToNative::Boxes(boxes)) => {
                let front = self.boxes.front;
                self.boxes = boxes;
                if self.boxes.front != front {
                    self.looks();
                }
            }
            ServerMsg::Native(ToNative::Mission(mission)) => self.mission = mission,
            ServerMsg::Native(ToNative::OpenView(viewing)) => {
                self.opened.push(viewing);
                self.in_own_views = true;
                self.looks();
            }
            ServerMsg::Native(ToNative::CloseViews {}) => {
                self.closed += 1;
                self.in_own_views = false;
                self.looks();
            }
            ServerMsg::Native(ToNative::View { tab, view }) => {
                self.views.push(view.as_ref().map(|v| v.shown.clone()));
                let Some(view) = view else {
                    self.open.remove(&tab);
                    self.stood.remove(&tab);
                    return;
                };
                let (told, keys) = (view.covers, view.keys);
                self.open.insert(tab, view);
                if let Some(covers) = self.stood.get(&tab).copied().filter(|c| *c != told) {
                    let said = ViewSaid::Stands { covers, keys };
                    self.send(FromNative::View { tab, said });
                }
            }
            ServerMsg::Native(ToNative::ViewLeft { tab }) => {
                self.open.get_mut(&tab).expect("a view").keys = false;
            }
            ServerMsg::Native(ToNative::ViewRun { offer, .. }) => self.view_runs.push(offer),
            ServerMsg::Native(ToNative::ViewPicture { of, key, .. }) => {
                self.view_pictures.push((of, key.unwrap()))
            }
            ServerMsg::Native(ToNative::Forget(_)) => {}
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

    /// Takes what comes within `left`; false with nothing.
    fn take_next(&mut self, left: Duration) -> bool {
        match self.rx.recv_timeout(left) {
            Ok(Came::Native(msg)) => self.take(msg),
            Ok(Came::Core(msg)) => self.take_core(msg),
            Err(_) => return false,
        }
        true
    }

    /// Takes what comes until `pred`.
    pub fn wait(&mut self, what: &str, pred: impl Fn(&NativeClient) -> bool) {
        let deadline = common::deadline(Duration::from_secs(10));
        while !pred(self) {
            self.take_next(Duration::from_millis(50));
            assert!(
                Instant::now() < deadline,
                "no {what}: tab {:?} pane {:?} of {:?}\n{}\n{:?}\n{:?}",
                self.tab,
                self.pane,
                self.shown(),
                self.lines().join("\n"),
                self.boxes,
                self.exit
            );
        }
    }

    /// Takes what comes for a moment.
    pub fn settle(&mut self) {
        // A pane that goes on drawing never leaves one with nothing.
        let deadline = common::deadline(Duration::from_secs(3));
        while self.take_next(Duration::from_millis(300)) && Instant::now() < deadline {}
    }

    /// A pane's rows, as text.
    pub fn text_of(&self, pane: PaneId) -> Vec<String> {
        let Some(grid) = self.grids.get(&pane) else {
            return Vec::new();
        };
        let mut lines = vec![String::new(); grid.rows.into()];
        for row in &grid.lines {
            lines[row.row as usize] = text(row, grid.cols);
        }
        lines
    }

    /// What it draws in cells: its panes', then the boxes' shown as cells.
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for pane in self.shown() {
            lines.extend(self.text_of(pane));
        }
        for shown in &self.boxes.shown {
            if let What::Cells(cells) = &shown.what {
                for line in &cells.lines {
                    let runs = line.runs.iter().map(|r| (r.x, &r.cells));
                    lines.push(joined(runs, cells.cols));
                }
            }
        }
        lines
    }

    pub fn wait_text(&mut self, text: &str) {
        self.wait(text, |c| c.lines().iter().any(|l| l.contains(text)));
    }
}

fn joined<'a>(runs: impl Iterator<Item = (u16, &'a Vec<String>)>, cols: u16) -> String {
    let mut cells = vec![" ".to_string(); cols.into()];
    for (at, run) in runs {
        for (i, cell) in run.iter().enumerate() {
            cells[usize::from(at) + i] = cell.clone();
        }
    }
    cells.concat()
}

fn text(row: &grid::Row, cols: u16) -> String {
    joined(row.runs.iter().map(|r| (r.col, &r.cells)), cols)
}

fn first_pane(server: &TestServer) -> serde_json::Value {
    server.list()["sessions"][0]["tabs"][0]["panes"][0].clone()
}

/// The tab at this place in the list, by its id.
pub fn tab_at(server: &TestServer, at: usize) -> TabId {
    let id = server.list()["sessions"][0]["tabs"][at]["id"].clone();
    TabId(id.as_str().unwrap()[1..].parse().unwrap())
}

/// The tab a terminal has in front.
fn terminals_tab(server: &TestServer) -> TabId {
    let list = server.list();
    let tabs = list["sessions"][0]["tabs"].as_array().unwrap().clone();
    let at = tabs.iter().position(|t| t["current"] == true).unwrap();
    tab_at(server, at)
}

/// How many panes the terminals' tab in front has, and which is active there.
fn terminals_panes(server: &TestServer) -> (usize, Option<String>) {
    let list = server.list();
    let tabs = list["sessions"][0]["tabs"].as_array().unwrap().clone();
    let tab = tabs.into_iter().find(|t| t["current"] == true).unwrap();
    let panes = tab["panes"].as_array().unwrap().clone();
    let active = panes.iter().find(|p| p["active"] == true);
    let active = active.map(|p| p["id"].as_str().unwrap().to_string());
    (panes.len(), active)
}

#[test]
fn the_app_and_a_terminal_type_in_one_pane_each_at_its_own_size() {
    let server = TestServer::start();
    let mut terminal = server.attach_as("xterm-ghostty", 100, 30);
    terminal.wait_text("$");
    let mut native = NativeClient::attach(&server, 90, 24);
    native.wait_text("$");
    assert_eq!(native.hellos, [VERSION]);
    native.type_text("echo from''-app\n");
    native.wait_text("from-app");
    terminal.wait_text("from-app");
    // Used last, it sizes the pane it shows.
    let pane = native.pane.unwrap();
    native.wait("its size", |c| {
        (c.grids[&pane].cols, c.grids[&pane].rows) == (90, 24)
    });
    let is = |c: &NativeClient| (c.grids[&pane].cols, c.grids[&pane].rows);
    terminal.type_text("echo from''-terminal\r");
    terminal.wait_text("from-terminal");
    native.wait("the terminal's size", |c| is(c) != (90, 24));
    let text = "echo past''ed".to_string();
    native.send(FromNative::Paste {
        on: native.on(),
        text,
    });
    native.type_text("\n");
    native.wait_text("pasted");
    native.wait_text("from-terminal");
    native.wait("its size again", |c| is(c) == (90, 24));
    assert!(common::sent(&terminal.raw, b"\x1b["));
}

/// A tab the app leaves keeps its panes' size there until a terminal shows it.
#[test]
fn a_pane_off_the_apps_screen_keeps_its_size_until_a_terminal_shows_it() {
    let server = TestServer::start();
    let mut terminal = server.attach_as("xterm-ghostty", 100, 30);
    terminal.wait_text("$");
    let mut native = NativeClient::attach(&server, 90, 24);
    native.wait_text("$");
    server.ok(&["new-tab", "-d"]);
    native.wait("two tabs", |c| c.tabs.len() == 2);
    let (first, behind) = (tab_at(&server, 0), tab_at(&server, 1));
    native.go(behind);
    let size = |server: &TestServer| {
        let pane = &server.list()["sessions"][0]["tabs"][1]["panes"][0];
        (pane["cols"].as_u64(), pane["rows"].as_u64())
    };
    let its = (Some(90), Some(24));
    native.wait("its size", |_| size(&server) == its);
    native.go(first);
    native.settle();
    assert_eq!(size(&server), its);
    terminal.type_text("x");
    native.settle();
    assert_eq!(size(&server), its, "a terminal used in another tab");
    server.ok(&["select-tab", "-t", &behind.to_string()]);
    native.wait("the terminal's size", |_| size(&server) != its);
}

/// With the keys in its list of tabs, the app names no pane, and the one the
/// session has active is news to it when gone to.
#[test]
fn going_to_the_active_pane_from_the_list_of_tabs_is_told() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 120, 30);
    native.wait_text("$");
    let (tab, pane) = (native.tab.unwrap(), native.pane.unwrap());
    native.send(FromNative::Here(On { tab, pane: None }));
    native.settle();
    native.pane = None;
    server.ok(&["select-pane", "-t", &pane.to_string()]);
    native.wait("the pane", |c| c.pane == Some(pane));
}

#[test]
fn a_pane_a_command_opens_is_shown_only_where_the_app_has_the_keys() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 120, 30);
    native.wait_text("$");
    let (tab, first) = (native.tab.unwrap(), native.pane.unwrap());
    server.ok(&["new-tab", "-d"]);
    native.type_text("\n");
    let ids = |server: &TestServer| -> Vec<String> {
        let tabs = server.list()["sessions"][0]["tabs"]
            .as_array()
            .unwrap()
            .clone();
        tabs.iter()
            .flat_map(|t| t["panes"].as_array().unwrap().clone())
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect()
    };
    let behind = ids(&server)
        .into_iter()
        .find(|id| *id != first.to_string())
        .unwrap();
    // Another tab's Claude splits its own pane.
    let (code, _, err) = server.typed_in(&behind, &["split"]);
    assert_eq!((code, err.as_str()), (0, ""));
    native.settle();
    assert_eq!((native.tab, native.pane), (Some(tab), Some(first)));
    assert_eq!((native.shown(), ids(&server).len()), (vec![first], 3));
    let (code, _, err) = server.typed_in(&first.to_string(), &["split"]);
    assert_eq!((code, err.as_str()), (0, ""));
    native.wait("the pane it opened", |c| c.shown().len() == 2);
}

#[test]
fn a_split_a_resize_and_a_tab_change_in_one_leave_the_others_layout_alone() {
    let server = TestServer::start();
    let mut terminal = server.attach_as("xterm-ghostty", 160, 40);
    terminal.wait_text("$");
    let mut native = NativeClient::attach(&server, 120, 30);
    native.wait_text("$");
    let (tab, first) = (native.tab.unwrap(), native.pane.unwrap());
    // One made in the terminal is listed, and not put on the app's screen.
    terminal.send(b"\x1bL");
    native.wait("the new pane listed", |c| c.listed().len() == 2);
    native.settle();
    assert_eq!((native.shown(), native.pane), (vec![first], Some(first)));
    let made = *native.listed().iter().find(|p| **p != first).unwrap();
    let held = terminals_panes(&server);
    assert_eq!(held, (2, Some(made.to_string())));
    // Put on it, and typed in, the terminal's focus stays where it was.
    native.focus(first);
    native.type_text("echo in''-the-app\n");
    native.wait_text("in-the-app");
    assert_eq!(terminals_panes(&server), held);
    // One made in the app is beside the pane it came from there.
    native.key("M-L");
    native.wait("its own new pane", |c| c.shown().len() == 2);
    let new = native.shown()[1];
    assert_eq!(native.shown(), [first, new]);
    native.wait("the keys there", |c| c.pane == Some(new));
    native.type_text("echo in''-the-split\n");
    native.wait("what it says", |c| {
        c.text_of(new).iter().any(|l| l.contains("in-the-split"))
    });
    let (panes, active) = terminals_panes(&server);
    assert_eq!((panes, active), (3, held.1));
    // Moving, resizing and zooming are the app's to do, on its own screen.
    let whole = |server: &TestServer| {
        let tab = server.list()["sessions"][0]["tabs"][0].clone();
        (tab["zoomed"].clone(), terminals_panes(server))
    };
    let before = whole(&server);
    for key in ["M-Left", "M-s"] {
        native.key(key);
    }
    for name in ["zoom", "resize-left-5"] {
        native.run(name);
    }
    native.wait("what it is to do", |c| c.told_to.len() >= 4);
    native.settle();
    let own = ["select-pane-left", "focus-sidebar", "zoom", "resize-left-5"];
    assert_eq!(native.told_to, own);
    assert_eq!(whole(&server), before);
    // And each has a tab of its own in front.
    server.ok(&["new-tab", "-d"]);
    let other = tab_at(&server, 1);
    native.wait("the other tab", |c| c.tabs.len() == 2);
    native.go(other);
    native.wait_text("$");
    native.type_text("echo oth''er\n");
    native.wait_text("other");
    assert_eq!(terminals_tab(&server), tab);
    native.key("M-1");
    native.wait("the first tab", |c| c.tab == Some(tab));
    assert_eq!(native.shown(), [first, new], "as it was left");
    terminal.send(b"\x1b2");
    let until = common::deadline(Duration::from_secs(10));
    while terminals_tab(&server) != other {
        assert!(Instant::now() < until, "the terminal's tab");
        std::thread::sleep(Duration::from_millis(50));
    }
    native.settle();
    assert_eq!(native.tab, Some(tab));
}

#[test]
fn a_command_from_the_app_acts_on_the_apps_tab() {
    let server = TestServer::start();
    let mut terminal = server.attach_as("xterm-ghostty", 160, 40);
    terminal.wait_text("$");
    let mut native = NativeClient::attach(&server, 120, 30);
    native.wait_text("$");
    server.ok(&["new-tab", "-d", "-n", "second"]);
    let other = tab_at(&server, 1);
    let first = tab_at(&server, 0);
    native.wait("the other tab", |c| c.tabs.len() == 2);
    native.go(other);
    native.wait("the commands", |c| !c.commands.is_empty());
    native.wait_text("$");
    let evens = native.commands.iter().find(|c| c.name == "default-width");
    assert_eq!(evens.unwrap().words, "Even out this tab's panes");
    let off = native.commands.iter().find(|c| c.name == "take-pane-off");
    assert!(off.is_some_and(|c| c.own && !c.hidden), "in its palette");
    // A terminal shows every pane of a tab, so its palette has none.
    terminal.type_text("\x1bp");
    terminal.wait_text("Actions");
    terminal.type_text("pane zoom");
    terminal.wait_text("Zoom the pane in or out");
    for _ in 0.."zoom".len() {
        terminal.send(b"\x7f");
    }
    terminal.type_text("layout");
    let screen = terminal.wait_text("pane layout");
    assert!(!screen.iter().any(|l| l.contains("Take this pane off")));
    terminal.send(b"\x1b");
    native.run("toggle-pin");
    native.wait("it flagged", |c| {
        c.tabs.iter().any(|t| t.id.0 == other.0 && t.flagged)
    });
    assert!(!native.tabs.iter().any(|t| t.id.0 == first.0 && t.flagged));
    // A pane closed since takes no key meant for it.
    let gone = Some(On {
        tab: other,
        pane: Some(PaneId(9999)),
    });
    let key = Key::parse("x").unwrap();
    native.send(FromNative::Key { on: gone, key });
    native.type_text("echo to''-it\n");
    native.wait_text("to-it");
    assert!(!native.lines().concat().contains("xecho"));
    // A tab opened is the app's to show, the terminal's staying.
    native.run("new-tab");
    native.wait("a new tab", |c| {
        c.tab.is_some_and(|t| t != other && t != first)
    });
    native.wait_text("$");
    assert_eq!(terminals_tab(&server), first);
    // Closed, the app goes back, the terminal's still where it was.
    native.type_text("exit\n");
    native.wait("the tab before", |c| c.tab == Some(other));
    assert_eq!(terminals_tab(&server), first);
}

#[test]
fn a_tool_opened_in_the_app_stands_in_for_its_pane_until_it_closes() {
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "none"}"#);
    let mut terminal = server.attach_as("xterm-ghostty", 160, 40);
    terminal.wait_text("$");
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    crate::tabs::git(&repo, &["init", "-q"]);
    crate::tabs::git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    server.ok(&["new-tab", "-d", "-c", repo.to_str().unwrap()]);
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait("the tabs", |c| c.tabs.len() == 2);
    native.go(tab_at(&server, 1));
    native.wait_text("$");
    let shell = native.pane.unwrap();
    native.key("M-d");
    native.wait("the diff", |c| c.pane != Some(shell));
    let diff = native.pane.unwrap();
    assert_eq!(native.shown(), [diff]);
    native.wait("the pane behind it still listed", |c| {
        c.listed().contains(&shell) && c.listed().contains(&diff)
    });
    native.key("M-d");
    native.wait("the shell back", |c| c.shown() == [shell]);
    native.type_text("echo ba''ck\n");
    native.wait_text("back");
}

/// A tool opened and closed in the app gives its place back in a terminal,
/// not the focus to the pane that had it before.
#[test]
fn a_terminals_focus_stays_in_its_place_as_the_app_closes_a_tool_there() {
    let server = TestServer::start();
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    crate::tabs::git(&repo, &["init", "-q"]);
    crate::tabs::git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    let mut terminal = server.attach_as("xterm-ghostty", 160, 40);
    terminal.wait_text("$");
    let other = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"].clone();
    let shell = server.ok(&["split", "-c", repo.to_str().unwrap()]);
    let shell: PaneId = shell.trim().parse().unwrap();
    let both = [other.as_str().unwrap().parse().unwrap(), shell];
    server.ok(&["select-pane", "-t", other.as_str().unwrap()]);
    server.ok(&["select-pane", "-t", &shell.to_string()]);
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait("both", |c| c.listed().len() == 2);
    native.focus(shell);
    for _ in 0..2 {
        native.key("M-d");
        native.wait("the diff", |c| c.pane.is_some_and(|p| !both.contains(&p)));
        let diff = native.pane.map(|p| p.to_string());
        assert_eq!(terminals_panes(&server), (2, diff));
        native.key("M-d");
        native.wait("the shell back", |c| c.pane == Some(shell));
        assert_eq!(terminals_panes(&server), (2, Some(shell.to_string())));
    }
}

/// A diff opened in a terminal in the place of the pane the app shows is
/// shown there by the app's key, which closes it once it is.
#[test]
fn a_terminals_diff_comes_on_the_apps_screen_by_its_key() {
    let server = TestServer::start();
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    crate::tabs::git(&repo, &["init", "-q"]);
    crate::tabs::git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    std::fs::write(repo.join("new.txt"), "new\n").unwrap();
    let mut terminal = server.attach_as("xterm-ghostty", 160, 40);
    terminal.wait_text("$");
    server.ok(&["new-tab", "-c", repo.to_str().unwrap()]);
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait("the tabs", |c| c.tabs.len() == 2);
    native.go(tab_at(&server, 1));
    native.wait_text("$");
    let shell = native.pane.unwrap();
    native.settle();
    terminal.send(b"\x1bd");
    native.wait("the diff listed", |c| c.listed().len() == 2);
    let diff = native.listed().into_iter().find(|p| *p != shell).unwrap();
    assert_eq!(native.shown(), [shell]);
    native.settle();
    native.key("M-d");
    native.wait("it on the screen", |c| c.pane == Some(diff));
    native.key("M-d");
    native.wait("it closed", |c| !c.has(diff) && c.shown() == [shell]);
}

/// The key that closes a view on the screen shows one that isn't.
#[test]
fn a_view_off_the_apps_screen_comes_on_it_by_its_key_and_then_closes() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait_text("$");
    let (tab, pane) = (native.tab.unwrap(), native.pane.unwrap());
    native.settle();
    for (key, mark) in [
        ("M-v", "@pr_view"),
        ("M-i", "@ticket_view"),
        ("M-e", "@notes_pane"),
    ] {
        let view = server.ok(&["split", "-d", "-t", &pane.to_string()]);
        let view: PaneId = view.trim().parse().unwrap();
        server.ok(&["set", "-t", &view.to_string(), mark, "1"]);
        native.wait("it listed", |c| c.has(view));
        assert_eq!(native.shown(), [pane], "{key}");
        native.key(key);
        native.wait("it on the screen", |c| {
            c.shown() == [pane, view] && c.pane == Some(view)
        });
        native.key(key);
        native.wait("it closed", |c| !c.has(view) && c.shown() == [pane]);
        assert_eq!(native.tab, Some(tab));
    }
    // An image of the PR stands in for the pane it is of.
    let view = server.ok(&["split", "-d", "-t", &pane.to_string()]);
    let view: PaneId = view.trim().parse().unwrap();
    for (name, value) in [
        ("@parked_pane", pane.to_string()),
        ("@in_place", "pr-image".into()),
    ] {
        server.ok(&["set", "-t", &view.to_string(), name, &value]);
    }
    native.wait("the image listed", |c| c.has(view));
    native.run("pr-image");
    native.wait("the image on the screen", |c| c.pane == Some(view));
    native.run("pr-image");
    native.wait("the image closed", |c| !c.has(view));
}

/// The app may show a pane beside the tool in its place, which the session's
/// layout knows nothing of.
#[test]
fn a_claude_the_app_shows_beside_its_diff_is_gone_to_and_opened_from() {
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "none"}"#);
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    crate::tabs::git(&repo, &["init", "-q"]);
    crate::tabs::git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    std::fs::write(repo.join("new.txt"), "words\n").unwrap();
    common::stand_in::lazygit(&server.home.join("bin"));
    let mut native = NativeClient::attach(&server, 160, 30);
    server.ok(&["new-tab", "-d", "-c", repo.to_str().unwrap()]);
    native.wait("the tabs", |c| c.tabs.len() == 2);
    native.go(tab_at(&server, 1));
    native.wait_text("$");
    let (tab, claude) = (native.tab.unwrap(), native.pane.unwrap());
    crate::frontends::stand_in(&server, &core::PaneId(claude.0));
    native.key("M-d");
    native.wait("the diff", |c| {
        c.pane.is_some_and(|p| p != claude && c.has(p))
    });
    let diff = native.pane.unwrap();
    native.arranged.insert(tab, vec![claude, diff]);
    native.arrange();
    native.settle();
    native.key("M-c");
    native.wait("its Claude", |c| c.pane == Some(claude));
    native.settle();
    assert!(native.has(diff), "the diff goes on");
    assert_eq!(native.shown(), [claude, diff]);
    // A tool opens in its place as in any pane's.
    native.run("lazygit");
    native.wait("lazygit", |c| {
        c.shown().len() == 2 && !c.shown().contains(&claude)
    });
    assert!(native.shown().contains(&diff));
}

/// With the keys in the app's list of tabs, its commands are done to the pane
/// they were in, never the terminal's.
#[test]
fn a_command_from_the_apps_list_of_tabs_is_done_to_its_own_pane() {
    let server = TestServer::start();
    let mut terminal = server.attach_as("xterm-ghostty", 160, 40);
    terminal.wait_text("$");
    let tab = tab_at(&server, 0);
    let first: PaneId = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .and_then(|id| id.parse().ok())
        .unwrap();
    let second = server.ok(&["split", "-t", &first.to_string()]);
    let second: PaneId = second.trim().parse().unwrap();
    server.ok(&["select-pane", "-t", &second.to_string()]);
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait("two panes", |c| c.listed().len() == 2);
    native.focus(first);
    native.settle();
    let list = On { tab, pane: None };
    native.send(FromNative::Here(list));
    native.send(FromNative::Run {
        on: Some(list),
        name: "split-down".into(),
    });
    native.wait("a third pane", |c| c.listed().len() == 3);
    let panes = server.list()["sessions"][0]["tabs"][0]["panes"].clone();
    let at = |pane: PaneId| {
        let mut all = panes.as_array().unwrap().iter();
        all.position(|p| p["id"] == pane.to_string().as_str())
            .unwrap()
    };
    let new = *native
        .listed()
        .iter()
        .find(|p| **p != first && **p != second)
        .unwrap();
    assert_eq!(at(new), at(first) + 1, "{panes}");
}

/// The commands that open something from a pane work from the list too,
/// whose keys reach no pane.
#[test]
fn a_view_opens_from_the_apps_list_of_tabs() {
    let server = TestServer::start();
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    crate::tabs::git(&repo, &["init", "-q"]);
    crate::tabs::git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    std::fs::write(repo.join("new.txt"), "new\n").unwrap();
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait_text("$");
    server.ok(&["new-tab", "-c", repo.to_str().unwrap()]);
    native.wait("the tab", |c| c.tab == Some(tab_at(&server, 1)));
    native.wait_text("$");
    let (tab, shell) = (native.tab.unwrap(), native.pane.unwrap());
    native.settle();
    let list = On { tab, pane: None };
    for key in ["x", "M-v", "M-d"] {
        native.send(FromNative::Here(list));
        native.settle();
        native.send(FromNative::Key {
            on: Some(list),
            key: Key::parse(key).unwrap(),
        });
        if key == "x" {
            native.settle();
            assert!(!native.text_of(shell).join("").contains("x"));
            continue;
        }
        native.wait(key, |c| c.pane.is_some_and(|p| p != shell && c.has(p)));
        let view = native.pane.unwrap();
        native.settle();
        native.key(key);
        native.wait("it closed", |c| !c.has(view) && c.shown() == [shell]);
        native.settle();
    }
}

/// M-w in the app's list of tabs is for the row chosen there, which it says.
#[test]
fn a_command_of_a_row_of_the_apps_list_is_done_to_that_row() {
    let server = TestServer::start_with_settings(r#"{"confirm_close": false}"#);
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait_text("$");
    server.ok(&["new-tab", "-d"]);
    server.ok(&["new-tab", "-d"]);
    native.wait("three tabs", |c| c.tabs.len() == 3);
    let front = native.tab.unwrap();
    let (second, third) = (tab_at(&server, 1), tab_at(&server, 2));
    let list = |tab| On { tab, pane: None };
    native.send(FromNative::Here(list(front)));
    native.send(FromNative::Key {
        on: Some(list(front)),
        key: Key::parse("M-w").unwrap(),
    });
    native.wait("the app asked", |c| c.told_to == ["close-here"]);
    assert_eq!(native.tabs.len(), 3);
    for (tab, name) in [(third, "toggle-pin"), (second, "close-here")] {
        native.send(FromNative::Listed {
            on: list(tab),
            name: name.into(),
        });
    }
    native.wait("the row's closed", |c| {
        c.tabs.len() == 2 && c.tabs.iter().any(|t| t.id.0 == third.0 && t.flagged)
    });
    assert_eq!(native.tab, Some(front));
    // The one in front closed by its Claude's row, the list has the keys at
    // the one it came to.
    let claude = native.pane;
    crate::frontends::stand_in(&server, &core::PaneId(claude.unwrap().0));
    server.ok(&["split", "-d", "-t", &claude.unwrap().to_string()]);
    native.wait("two panes", |c| c.listed().len() == 2);
    native.send(FromNative::Listed {
        on: On {
            tab: front,
            pane: claude,
        },
        name: "close-here".into(),
    });
    native.wait("the list again", |c| {
        c.tab == Some(third) && c.told_to == ["close-here", "sidebar-select"]
    });
}

/// The list keeps the keys as a diff's row is closed from it.
#[test]
fn a_diff_closed_from_the_apps_list_leaves_the_keys_there() {
    let server = TestServer::start_with_settings(r#"{"confirm_close": false}"#);
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    crate::tabs::git(&repo, &["init", "-q"]);
    crate::tabs::git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    std::fs::write(repo.join("new.txt"), "new\n").unwrap();
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait_text("$");
    server.ok(&["new-tab", "-c", repo.to_str().unwrap()]);
    native.wait("the tab", |c| c.tab == Some(tab_at(&server, 1)));
    native.wait_text("$");
    let (tab, shell) = (native.tab.unwrap(), native.pane.unwrap());
    native.settle();
    native.key("M-d");
    native.wait("the diff", |c| {
        c.pane.is_some_and(|p| p != shell && c.has(p))
    });
    let diff = native.pane;
    native.settle();
    native.send(FromNative::Here(On { tab, pane: None }));
    native.settle();
    assert!(native.has(diff.unwrap()), "{:?}", native.lines());
    native.gone_to.clear();
    native.send(FromNative::Listed {
        on: On { tab, pane: diff },
        name: "close-here".into(),
    });
    native.wait("the diff closed", |c| !c.has(diff.unwrap()));
    native.settle();
    assert_eq!(
        (&native.told_to[..], &native.gone_to[..]),
        (&["sidebar-select".to_string()][..], &[][..])
    );
    native.wait("the shell back", |c| c.shown() == [shell]);
}

/// What `wt-jump` asks from the pane the app has the keys in.
#[test]
fn a_pane_jumped_to_from_the_app_has_the_keys_there() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait_text("$");
    let first = native.tab.unwrap();
    server.ok(&["new-tab", "-d"]);
    native.wait("the tabs", |c| c.tabs.len() == 2);
    let other = tab_at(&server, 1);
    let second = server.ok(&["split", "-d", "-t", &other.to_string()]);
    let second: PaneId = second.trim().parse().unwrap();
    native.wait("its pane", |c| c.has(second));
    native.type_text(&format!(
        "{} switch-client -t {second}\n",
        env!("CARGO_BIN_EXE_switchboard")
    ));
    native.wait("that pane", |c| {
        c.tab == Some(other) && c.pane == Some(second)
    });
    assert_eq!(terminals_tab(&server), first);
}

/// A press, and a jump to a tab, from a pane the app hasn't the keys in are
/// still the app's when it was used last: about its own tab, not a
/// terminal's.
#[test]
fn a_command_from_another_pane_acts_where_the_app_is() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait_text("$");
    let first = tab_at(&server, 0);
    server.ok(&["new-tab", "-d"]);
    server.ok(&["new-tab", "-d"]);
    native.wait("the tabs", |c| c.tabs.len() == 3);
    let (its, caller) = (tab_at(&server, 1), tab_at(&server, 2));
    native.go(its);
    native.wait_text("$");
    native.type_text("true\n");
    native.settle();
    let binary = env!("CARGO_BIN_EXE_switchboard");
    let runs = |command: &str| {
        let line = format!("{binary} {command}");
        server.ok(&["send-keys", "-t", &caller.to_string(), &line, "Enter"]);
    };
    let pinned = |tab: TabId| {
        let shown = server.ok(&["show", "-t", &tab.to_string(), "@pinned"]);
        shown.trim() == "1"
    };

    runs("press toggle-pin");
    let deadline = common::deadline(Duration::from_secs(10));
    while !pinned(its) {
        assert!(Instant::now() < deadline, "the app's tab was not flagged");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!pinned(first) && !pinned(caller));

    runs(&format!("switch-client -t {caller}"));
    native.wait("that tab", |c| c.tab == Some(caller));
    assert_eq!(terminals_tab(&server), first);
}

/// A reminder goes once its own tab was typed in, not another of the app's.
#[test]
fn typing_in_another_tab_of_the_apps_keeps_a_reminder() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 120, 30);
    native.wait_text("$");
    let first = tab_at(&server, 0);
    server.ok(&["new-tab", "-d"]);
    native.wait("the tabs", |c| c.tabs.len() == 2);
    native.go(tab_at(&server, 1));
    native.wait_text("$");
    let shown = first.to_string();
    let option = |name: &str| server.ok(&["show", "-t", &shown, name]).trim().to_string();
    server.ok(&["set", "-t", &shown, "@remind_at", "1"]);
    let deadline = common::deadline(Duration::from_secs(10));
    while option("@remind_said") != "1" {
        assert!(Instant::now() < deadline, "it was never told");
        std::thread::sleep(Duration::from_millis(50));
    }
    // The box that told it takes the first key.
    native.type_text("\n");
    native.settle();
    native.type_text("echo ty''ped\n");
    native.wait_text("typed");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(option("@remind_at"), "1");
}

/// M-a in the app follows the app's own filter to a repository, whatever the
/// terminal's is: it passes over a tab waiting under the app's Other repos,
/// not over one only the terminal's filter leaves out, and goes to another
/// repository's reminder come due after the filtered one's own tabs. The
/// terminal's sidebar stays as it was.
#[test]
fn the_app_goes_to_what_needs_you_by_its_own_filter() {
    let server = TestServer::start();
    let [alpha, beta] = ["alpha", "beta"].map(|name| {
        let dir = server.dir.path().join(name);
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        dir.canonicalize().unwrap()
    });
    let mut native = NativeClient::attach_drawing_views(&server, 120, 30);
    native.wait_text("$");
    for dir in [&alpha, &beta, &beta] {
        server.ok(&["new-tab", "-d", "-c", &dir.to_string_lossy()]);
    }
    let key = |dir: &std::path::Path| Some(dir.to_string_lossy().into_owned());
    native.wait("each tab's repository", |c| {
        let of = |dir| {
            c.tabs
                .iter()
                .filter(|t| t.repository_key == key(dir))
                .count()
        };
        (of(&alpha), of(&beta)) == (1, 2)
    });
    let of = |dir: &std::path::Path| -> Vec<TabId> {
        let its = native.tabs.iter().filter(|t| t.repository_key == key(dir));
        its.map(|t| TabId(t.id.0)).collect()
    };
    let (first, ant, bee, wasp) = (
        tab_at(&server, 0),
        of(&alpha)[0],
        of(&beta)[0],
        of(&beta)[1],
    );
    for tab in [ant, bee] {
        let tabs = server.list()["sessions"][0]["tabs"]
            .as_array()
            .unwrap()
            .clone();
        let its = tabs.iter().find(|t| t["id"] == tab.to_string()).unwrap();
        let pane = its["panes"][0].clone();
        let session = serde_json::json!({"sessionId": format!("s-{tab}")});
        crate::agent::session_file(&server.home, pane["pid"].as_u64().unwrap(), session);
        let pane = pane["id"].clone();
        let ask = serde_json::json!({"tool_name": "Bash", "tool_input": {"command": "ls"}});
        crate::agent::hook(&server, pane.as_str().unwrap(), "PermissionRequest", ask);
    }
    native.wait("both waiting", |c| {
        c.tabs.iter().filter(|t| t.group == "needs").count() == 2
    });

    // The terminal's filter is to the other one.
    server.ok(&["sidebar-repo", &beta.to_string_lossy()]);
    let filters = BTreeMap::from([("main".to_string(), alpha.clone())]);
    native.send(FromNative::Repositories(filters.clone()));
    let next = |native: &mut NativeClient, from: TabId| {
        native.go(from);
        native.settle();
        native.key("M-a");
        native.settle();
        native.tab
    };
    assert_eq!(next(&mut native, first), Some(ant));
    assert_eq!(
        next(&mut native, ant),
        Some(ant),
        "bee is under Other repos"
    );
    // The box that says so takes the next key.
    native.type_text("\n");
    native.wait("its box closed", |c| c.boxes.shown.is_empty());

    native.send(FromNative::Repositories(BTreeMap::new()));
    assert_eq!(next(&mut native, ant), Some(bee));
    native.send(FromNative::Repositories(filters));

    server.ok(&["set", "-t", &wasp.to_string(), "@remind_at", "1"]);
    native.wait("its reminder due", |c| {
        c.tabs
            .iter()
            .any(|t| t.reminder.as_ref().is_some_and(|r| r.due))
    });
    // The box that tells it takes the first key.
    native.wait("its box", |c| !c.boxes.shown.is_empty());
    native.type_text("\n");
    native.wait("its box closed", |c| c.boxes.shown.is_empty());
    assert_eq!(next(&mut native, first), Some(ant));
    assert_eq!(next(&mut native, ant), Some(wasp));

    // A tab's menu goes there in the app alone too.
    native.go(first);
    native.settle();
    let mut mac = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let on = Target::Tab {
        tab: core::TabId(ant.0),
    };
    let done = mac.run("open-diff", on, &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    native.wait("the app at its tab", |c| c.tab == Some(ant));
    assert_eq!(server.list()["sessions"][0]["tabs"][0]["current"], true);

    let side = server.list()["sessions"][0]["sidebar"].clone();
    assert_eq!(side["repo"], beta.to_string_lossy().as_ref());
    assert_eq!(side["repo_open"], false);
}

/// What a pane's program copies reaches the clipboard from the pane the app
/// has the keys in alone, wherever the terminal's are.
#[test]
fn a_program_copies_only_from_the_pane_the_app_has_the_keys_in() {
    let server = TestServer::start();
    let mut terminal = server.attach(160, 30);
    terminal.wait_text("$");
    server.ok(&["new-tab", "-d"]);
    let mut native = NativeClient::attach(&server, 120, 30);
    native.wait("the tabs", |c| c.tabs.len() == 2);
    let shared = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"].clone();
    let other = tab_at(&server, 1);
    native.go(other);
    native.wait_text("$");
    let own = native.pane.unwrap().to_string();
    let copies = |pane: &str, coded: &str, done: &str| {
        let command = format!("printf '\\033]52;c;{coded}\\007'; echo {done}''ed");
        server.ok(&["send-keys", "-t", pane, "-l", &command]);
        server.ok(&["send-keys", "-t", pane, "Enter"]);
        let deadline = common::deadline(Duration::from_secs(10));
        while !server
            .ok(&["capture-pane", "-t", pane])
            .contains(&format!("{done}ed"))
        {
            assert!(Instant::now() < deadline, "{done}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    // The terminal's sidebar has its keys, which is nothing to the app.
    terminal.type_text("\x1bs");
    native.settle();
    native.type_text("\n");
    native.settle();
    copies(&own, "b3du", "copi");
    native.wait("its own copy", |c| c.clipboard == ["own"]);
    native.send(FromNative::Here(On {
        tab: other,
        pane: None,
    }));
    native.settle();
    copies(shared.as_str().unwrap(), "b3RoZXI=", "tri");
    native.settle();
    assert_eq!(native.clipboard, ["own"]);
}

#[test]
fn a_tab_the_app_shows_is_told_from_the_terminals() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 90, 24);
    native.wait_text("$");
    assert!(!native.light());
    let tab = native.tab.unwrap().to_string();
    server.ok(&["set", "-t", &tab, "@tab_name", "planning"]);
    native.wait("the tab's name", |c| c.title().contains("planning"));
    common::write_settings(&server.home, serde_json::json!({ "theme": "light" }));
    native.wait("a light screen", |c| c.light());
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
    native.key("M-p");
    native.wait("its palette", |c| c.palettes == 1);
    // Esc in a box a command picked in it opened goes back to it.
    native.send(FromNative::Picked("search-everything".into()));
    native.run("search-everything");
    native.wait_text("Search");
    native.key("Escape");
    native.wait("back to it", |c| c.palettes == 2);
    // Over mission control, and by a command.
    native.run("mission-control");
    native.wait("mission control", |c| c.boxes.front == Window::Mission);
    server.ok(&["press", "palette"]);
    native.wait("it again", |c| c.palettes == 3);
    assert!(native.boxes.shown.is_empty());
    // For another tab, it comes once that tab is the one shown.
    server.ok(&["new-tab", "-d"]);
    let other = server.list()["sessions"][0]["tabs"][1]["id"].clone();
    let other = TabId(other.as_str().unwrap()[1..].parse().unwrap());
    assert_ne!(native.tab, Some(other));
    native.send(FromNative::Open(other));
    native.key("M-p");
    native.wait("it for the other tab", |c| c.palettes == 4);
    assert_eq!(native.tab, Some(other));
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
    native.run("search-linear");
    native.run("split-right");
    native.wait("two panes", |c| c.shown().len() == 2);
    assert!(!server.state.join("palette/recent").exists());
    // A key after the prefix, as the app sends the two.
    native.key("M-b");
    native.key("%");
    native.wait("three panes", |c| c.shown().len() == 3);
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
    native.run("search-everything");
    native.wait_text("Search");
    native.type_text("typed");
    native.wait_text("typed");
    for name in ["close-tab", "search-everything", "new-claude-tab"] {
        native.run(name);
    }
    native.type_text("more");
    native.wait_text("typedmore");
    // Nor from mission control's window, with the search left in the other.
    native.run("mission-control");
    native.wait("mission control", |c| c.boxes.front == Window::Mission);
    native.run("search-everything");
    native.settle();
    assert_eq!(native.boxes.front, Window::Mission);
    native.send(FromNative::Front(Window::Main));
    native.wait("the workspace", |c| c.boxes.front == Window::Main);
    native.wait_text("typedmore");
    native.key("Escape");
    native.wait("the search closed", |c| {
        !c.lines().concat().contains("typed")
    });
    for _ in 0..2 {
        native.run("close-tab");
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
    let first = native.tab.unwrap().to_string();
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
    native.run(&find.name);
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
        day: None,
    };
    native.send(FromNative::Viewing(Some(viewing("tabs"))));
    native.wait("Notes' commands gone", |c| !of_notes(c));
    native.send(FromNative::Viewing(None));
    native.wait("Notes' commands again", of_notes);
}

#[test]
fn the_last_closed_tab_reopens_from_a_view_the_client_draws() {
    let mut server = TestServer::start();
    let dir = server.home.join("work");
    std::fs::create_dir_all(&dir).unwrap();
    let closing = serde_json::json!({
        "at": jiff::Timestamp::now().as_millisecond(), "id": "@9", "index": 3, "name": "old work",
        "tabName": "old work", "kind": "closed", "path": dir, "lived": 60_000,
    });
    std::fs::write(server.state.join("closed.jsonl"), format!("{closing}\n")).unwrap();
    // The server reads it as it starts.
    server.restart();
    let mut native = NativeClient::attach_drawing_views(&server, 100, 24);
    native.wait_text("$");
    let tabs = || {
        server.list()["sessions"][0]["tabs"]
            .as_array()
            .map_or(0, Vec::len)
    };
    let had = tabs();
    native.key("M-Space");
    native.wait("mission control", |c| c.in_own_views);
    native.key("M-T");
    native.wait("mission control closed", |c| c.closed == 1);
    assert_eq!(tabs(), had + 1);
    // With none left the view stays, and the message says so.
    native.key("M-Space");
    native.wait("mission control again", |c| c.opened.len() == 2);
    native.key("M-T");
    native.settle();
    assert_eq!((native.closed, tabs()), (1, had + 1));
}

#[test]
fn a_box_over_the_clients_own_view_passes_nothing_to_the_pane_under_it() {
    let server = TestServer::start();
    let mut native = NativeClient::attach_drawing_views(&server, 100, 24);
    native.wait_text("$");
    native.key("M-Space");
    native.wait("mission control", |c| !c.opened.is_empty());
    let tip = |native: &mut NativeClient, name: &str| {
        server.ok(&["tip", name]);
        native.wait("the tip", |c| !c.boxes.shown.is_empty());
    };
    tip(&mut native, "pinned");
    native.key("x");
    native.wait("the tip gone", |c| c.boxes.shown.is_empty());
    tip(&mut native, "waiting");
    native.send(FromNative::Paste {
        on: None,
        text: "pasted".into(),
    });
    native.wait("the tip gone", |c| c.boxes.shown.is_empty());
    // A box that keeps the keys has the workspace's own too.
    server.ok(&["press", "rename-tab"]);
    native.wait("the name asked for", |c| !c.boxes.shown.is_empty());
    native.key("M-1");
    native.key("M-Space");
    native.key("M-O");
    native.settle();
    assert_eq!((native.closed, native.opened.len()), (0, 1));
    assert_eq!(native.boxes.shown.len(), 1, "the box stays");
    native.key("Escape");
    native.wait("no box", |c| c.boxes.shown.is_empty());
    // Pictures beside the pane stay up, and take none.
    let picture = server.home.join("shot.png");
    image::RgbaImage::new(20, 20).save(&picture).unwrap();
    server.ok(&["look", picture.to_str().unwrap()]);
    native.wait("the pictures", |c| !c.boxes.shown.is_empty());
    native.key("M-y");
    native.key("M-Escape");
    native.program_key("z");
    native.send(FromNative::Paste {
        on: None,
        text: "pasted".into(),
    });
    native.settle();
    assert_eq!(native.boxes.shown.len(), 1, "the pictures stay");
    native.key("M-Space");
    native.wait("mission control closed", |c| c.closed == 1);
    native.type_text("echo aft''er\n");
    native.wait_text("$ echo aft''er");
    // One that passes them on goes, and the key does what it does.
    native.key("M-Escape");
    native.wait("no pictures", |c| c.boxes.shown.is_empty());
    native.key("M-Space");
    native.wait("mission control again", |c| c.opened.len() == 2);
    tip(&mut native, "jump");
    native.key("M-1");
    native.wait("both gone", |c| c.closed == 2 && c.boxes.shown.is_empty());
}

#[test]
fn a_pane_that_takes_easy_modes_keys_is_said_and_gets_them_as_ghostty_sends_them() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    assert!(!native.easy());
    native.type_text("cat -v\n");
    let pane = native.pane.unwrap().to_string();
    server.ok(&["set", "-t", &pane, "@notes_cmd_keys", "1"]);
    native.wait("easy mode's pane", |c| c.easy());
    native.key("C-M-S-s");
    native.type_text("saved\n");
    native.wait_text("^[[115;8usaved");
    // A tip hands its keys on, so they are the pane's still.
    server.ok(&["tip", "pinned"]);
    native.wait_text("Pinned.");
    assert!(native.easy());
}

#[test]
fn a_key_for_the_program_is_no_binding_of_mission_controls() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 200, 40);
    native.wait_text("$");
    let first = native.tab.unwrap();
    server.ok(&["new-tab", "-n", "second"]);
    native.wait("the second tab", |c| c.tab != Some(first));
    native.key("M-Space");
    native.wait("mission control", |c| c.mission.is_some());
    native.program_key("M-1");
    native.settle();
    assert_ne!(native.tab, Some(first));
    native.key("M-1");
    native.wait("the first tab", |c| c.tab == Some(first));
}

#[test]
fn a_key_for_the_program_passes_the_bindings_and_typed_text_reaches_it() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    native.type_text("cat -v\n");
    // M-b is the prefix, and M-Left another pane.
    native.program_key("M-b");
    native.program_key("M-Left");
    native.type_text("d\n");
    native.wait_text("^[b^[[1;3Dd");
    // It ends a C-w's wait for its direction, so the h is typed.
    native.key("C-w");
    native.program_key("M-b");
    native.type_text("here\n");
    native.wait_text("^[bhere");
    native.type_text("\u{4}");
    native.type_text("echo 日本é''x\n");
    native.wait_text("日本éx");
}

#[test]
fn a_terminals_copy_mode_takes_none_of_the_apps_keys() {
    let server = TestServer::start();
    let mut terminal = server.attach_as("xterm-ghostty", 100, 30);
    terminal.wait_text("$");
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    terminal.send(b"\x1bb[");
    terminal.wait_text("[0]");
    // The app's own copy mode is on its own screen.
    native.key("M-b");
    native.key("[");
    native.wait("copy mode", |c| c.told_to == ["copy-mode"]);
    native.type_text("echo ty''ped\n");
    native.wait_text("typed");
}

#[test]
fn a_panes_program_is_told_the_colors_a_native_client_draws_in() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 200, 30);
    native.wait_text("$");
    common::write_settings(&server.home, serde_json::json!({ "theme": "light" }));
    native.wait("a light screen", |c| c.light());
    let script =
        r#"printf '\033]11;?\007'; IFS= read -rs -d $'\a' bg; echo "bg:${bg#*;}"; sleep 30"#;
    server.ok(&["new-tab", "-n", "ask", "--", "bash", "-c", script]);
    native.wait_text("bg:rgb:ffff/ffff/ffff");
    // A terminal beside it answers for itself, until it leaves.
    let mut client = server.attach(200, 30);
    client.wait_text("$");
    client.send(b"\x1b]11;rgb:fafa/f8f8/f0f0\x1b\\");
    let ask = |name: &str| {
        let script = script.replace("bg:", &format!("{name}:"));
        server.ok(&["new-tab", "-n", name, "--", "bash", "-c", &script]);
    };
    std::thread::sleep(Duration::from_millis(200) * common::patience());
    ask("both");
    client.wait_text("both:rgb:fafa/f8f8/f0f0");
    drop(client);
    native.wait("the terminal gone", |_| {
        server.list()["clients"].as_array().unwrap().len() == 1
    });
    ask("alone");
    native.wait_text("alone:rgb:ffff/ffff/ffff");
}

#[test]
fn a_native_client_of_another_version_is_told_the_servers() {
    let server = TestServer::start();
    let mut native = NativeClient::attach_speaking(&server, 90, 24, VERSION + 1, true, false);
    native.wait("the end", |c| c.exit.is_some());
    assert_eq!(native.hellos, [VERSION]);
    let why = native.exit.clone().flatten().unwrap();
    assert!(why.contains(&format!("version {VERSION}")), "{why}");
    assert!(native.look.is_none(), "it was told nothing more");
}

#[test]
fn a_panes_rows_scrolled_out_of_view_are_asked_for() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 100, 24);
    native.wait_text("$");
    native.type_text("seq 1 200; echo do''ne\n");
    native.wait_text("done");
    native.settle();
    let pane = native.pane.unwrap();
    let grid = &native.grids[&pane];
    assert!(!grid.takes_mouse && !grid.wheel_as_arrows);
    let (total, cols) = (grid.history, grid.cols);
    let wanted = Wanted::History {
        pane: core::PaneId(pane.0),
        first: total - 7,
        rows: 7,
    };
    let Reply::History { rows, .. } = native.ask(wanted) else {
        panic!("no rows");
    };
    // The numbers follow one another, into the first row of its screen.
    let mut rows: Vec<String> = rows.iter().map(|r| text(r, cols)).collect();
    rows.push(native.text_of(pane)[0].clone());
    let numbers: Vec<u32> = rows.iter().map(|r| r.trim().parse().unwrap()).collect();
    assert_eq!(numbers.len(), 8);
    assert!(numbers.windows(2).all(|n| n[1] == n[0] + 1), "{numbers:?}");
    // A line too long for its row goes on in the next.
    let long = "w".repeat(usize::from(cols) + 5);
    native.type_text(&format!("clear; echo {}''w; echo short\n", &long[1..]));
    native.wait("the long line", |c| {
        let rows = &c.grids[&pane].lines;
        let row = |n: u32| rows.iter().find(|r| r.row == n);
        row(0).is_some_and(|r| r.wraps && text(r, cols).starts_with('w'))
            && row(1).is_some_and(|r| !r.wraps)
            && row(2).is_some_and(|r| text(r, cols).starts_with("short"))
    });
    // On another screen that takes no mouse, the wheel is arrows.
    native.type_text("printf '\\033[?1049h'\n");
    native.wait("the other screen", |c| c.grids[&pane].wheel_as_arrows);
    native.type_text("printf '\\033[?1000h'\n");
    native.wait("the mouse taken", |c| {
        let grid = &c.grids[&pane];
        grid.takes_mouse && !grid.wheel_as_arrows
    });
}

#[test]
fn a_panes_picture_is_placed_in_its_grid_and_read_once() {
    // Whatever is chosen for terminals.
    let server = TestServer::start_with_settings(r#"{"image_protocol": "kitty"}"#);
    let mut native = NativeClient::attach(&server, 100, 30);
    native.wait_text("$");
    let mut terminal = server.attach_as("xterm-ghostty", 100, 30);
    terminal.wait_text("$");
    let pane = first_pane(&server)["id"].as_str().unwrap().to_string();
    server.ok(&["set", "-t", &pane, "@allow_passthrough", "1"]);
    server.show_picture(&mut terminal, &pane);
    let pane = native.pane.unwrap();
    let placed = |c: &NativeClient| c.grids.get(&pane)?.pictures.first().cloned();
    native.wait("the picture", |c| placed(c).is_some());
    let at = placed(&native).unwrap();
    assert_eq!((at.col, at.row), (2, 1), "in the pane's own cells");
    assert_eq!((at.cols, at.rows), (4, 2));
    assert_eq!((at.of_cols, at.of_rows), (4, 2));
    let picture = at.picture.clone();
    let read = |c: &mut NativeClient| {
        let picture = picture.clone();
        let Reply::Picture { media, data, .. } = c.ask(Wanted::Picture { picture }) else {
            panic!("no picture");
        };
        assert_eq!(media, "image/png");
        let bytes = switchboard::util::unbase64(data.as_bytes()).unwrap();
        image::load_from_memory(&bytes).unwrap().to_rgba8()
    };
    let png = image::open(server.dir.path().join("four.png")).unwrap();
    assert_eq!(read(&mut native), png.to_rgba8());
    assert!(
        !native.lines().concat().contains('\u{10EEEE}'),
        "a placeholder"
    );
    // Given again, as Notes does, and shown to one attaching later.
    server.ok(&["send-keys", "-t", &pane.to_string(), "-l", "clear"]);
    server.ok(&["send-keys", "-t", &pane.to_string(), "Enter"]);
    native.wait("the picture gone", |c| placed(c).is_none());
    let again = format!("cat {}", server.dir.path().join("picture.out").display());
    server.ok(&["send-keys", "-t", &pane.to_string(), "-l", &again]);
    server.ok(&["send-keys", "-t", &pane.to_string(), "Enter"]);
    native.wait("the picture again", |c| placed(c).is_some());
    assert_eq!(placed(&native).unwrap().picture, picture, "the same one");
    let mut later = NativeClient::attach(&server, 100, 30);
    later.wait("the picture for another", |c| placed(c).is_some());
    read(&mut later);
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
    native.run("work-note-continuously");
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
    native.wait("Notes in front", |c| c.title().contains("Notes"));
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
        c.boxes.front == Window::Main && c.title().contains("home")
    });
    assert!(native.mission.is_some());
}

/// Whatever was used last, and wherever the command was run, what is chosen
/// for the app comes up in it, and the terminal's tab stays.
#[test]
fn a_tab_chosen_for_the_app_leaves_the_terminals() {
    let server = TestServer::start();
    let mut terminal = server.attach(120, 30);
    terminal.wait_text("$");
    let mut native = NativeClient::attach(&server, 120, 30);
    native.wait_text("$");
    let first = native.tab.unwrap();
    server.ok(&["new-tab", "-d", "-n", "other"]);
    let other = server.list()["sessions"][0]["tabs"][1].clone();
    let id = other["id"].as_str().unwrap();
    terminal.type_text("echo us''ed\r");
    terminal.wait_text("used");
    server.ok(&["switch-client", "-a", "-t", id]);
    native.wait("the other tab", |c| c.tab.is_some_and(|t| t != first));
    assert_eq!(server.list()["sessions"][0]["tabs"][0]["current"], true);
}

/// Going to a tab leaves the panes the app shows there as they were,
/// whatever a terminal split there since.
#[test]
fn a_tab_gone_to_keeps_the_apps_panes_and_not_a_terminals() {
    let server = TestServer::start();
    let mut native = NativeClient::attach(&server, 160, 30);
    native.wait_text("$");
    let first = tab_at(&server, 0);
    let its = native.pane.unwrap();
    server.ok(&["new-tab", "-d"]);
    native.wait("the tabs", |c| c.tabs.len() == 2);
    native.go(tab_at(&server, 1));
    native.wait_text("$");
    native.settle();
    let mut terminal = server.attach(120, 30);
    terminal.wait_text("$");
    terminal.type_text("\x1bJ");
    native.wait("the split", |c| c.tabs.iter().any(|t| t.panes.len() == 2));
    server.ok(&["switch-client", "-a", "-t", &first.to_string()]);
    native.wait("the tab", |c| c.tab == Some(first));
    native.settle();
    assert_eq!(native.gone_to.last().unwrap().pane, None);
    assert_eq!(native.shown(), [its]);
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
fn an_upgrade_keeps_the_apps_own_tab_in_front() {
    let (server, _bin) = TestServer::start_from_copy();
    let mut terminal = server.attach_as("xterm-ghostty", 100, 30);
    terminal.wait_text("$");
    let mut native = NativeClient::attach(&server, 100, 30);
    native.wait_text("$");
    server.ok(&["new-tab", "-d"]);
    let (first, other) = (tab_at(&server, 0), tab_at(&server, 1));
    native.wait("the other tab", |c| c.tabs.len() == 2);
    native.go(other);
    native.wait_text("$");
    native.type_text("echo bef''ore\n");
    native.wait_text("before");
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    // Before the new build's word, and so before it is told again.
    native.type_text("echo aft''er\n");
    native.wait("the new build's word", |c| c.hellos.len() == 2);
    native.wait_text("after");
    assert_eq!((native.tab, terminals_tab(&server)), (Some(other), first));
    // It goes back to the tab it came from.
    native.key("M-1");
    native.wait("the first tab", |c| c.tab == Some(first));
    native.key("M-Tab");
    native.wait("the tab before", |c| c.tab == Some(other));
    assert_eq!(terminals_tab(&server), first);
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

    fn shows(client: &NativeClient, address: &str) -> bool {
        client.page().is_some_and(|(_, at)| at == address)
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
        native.wait("the page", |c| shows(c, first));
        // Its view is put beside the pane it was opened from.
        let view = native.page().unwrap().0;
        native.wait("the view's place", |c| c.shown().contains(&view));
        // Both show it: Chrome runs, for the terminal.
        wait_call(&calls, "Page.navigate", first, 0, &server);
        assert_eq!(count(&calls, "Browser.close", ""), 0);
        // Its page is open there, not still loading.
        terminal.wait_text("example.com");

        // Opened again where it is, it is told again, which loads it again.
        native.settle();
        native.loads.clear();
        browse(&server, first);
        native.wait("the page again", |c| c.loads == [view]);
        wait_call(&calls, "Page.navigate", first, 1, &server);
        terminal.wait_text("example.com");
        native.settle();

        // Moved in the native client, it moves in Chrome.
        let tab = native.tab.unwrap();
        native.loads.clear();
        // An address the view may not open first, which would show after.
        native.went("http://example.com/plain");
        native.went("file:///etc/passwd");
        native.went(second);
        wait_call(&calls, "Page.navigate", second, 0, &server);
        let said = server.ok(&["show", "-t", &tab.to_string(), "@tab_browse"]);
        assert_eq!(said.trim(), second);
        for refused in ["http://example.com/plain", "file:///etc/passwd"] {
            assert_eq!(count(&calls, "Page.navigate", refused), 0, "{refused}");
        }
        native.settle();
        assert!(native.loads.is_empty(), "it isn't told its own move");
        // Moved elsewhere, it is told.
        server.ok(&["set", "-t", &tab.to_string(), "@tab_browse", first]);
        native.wait("the move", |c| shows(c, first));
        native.went(second);
        wait_call(&calls, "Page.navigate", second, 1, &server);

        // Typed in its address bar, words are searched for and it is told
        // where to go, there already or not.
        let found = "https://duckduckgo.com/?q=two+words";
        for loads in [vec![], vec![view]] {
            native.loads.clear();
            native.act_on("go-to-page", view, &[("address", "two words")]);
            native.wait("the search", |c| shows(c, found) && c.loads == loads);
            native.settle();
        }

        // Where Chrome is sent from there isn't where the client goes.
        let private = "https://example.com/private";
        native.went(private);
        terminal.wait_text("example.com/login");
        native.settle();
        native.wait("the page it went to", |c| shows(c, private));
        native.settle();
        assert!(shows(&native, private), "Chrome's redirect led");
        let said = server.ok(&["show", "-t", &tab.to_string(), "@tab_browse"]);
        assert_eq!(said.trim(), private);

        // An address the view may not open, set by a command, is no page.
        let tab_named = tab.to_string();
        let set = |to: &str| server.ok(&["set", "-t", &tab_named, "@tab_browse", to]);
        set("file:///etc/passwd");
        native.wait("no page", |c| c.page().is_none());
        set(private);
        native.wait("the page", |c| c.page().is_some());

        // The terminal gone, Chrome closes; one attaching starts it again
        // on the page it was left at.
        let closed = count(&calls, "Browser.close", "");
        terminal.detach();
        wait_call(&calls, "Browser.close", "", closed, &server);
        let third = "https://example.com/three";
        native.went(third);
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
        native.wait("the page", |c| c.page().is_some());
        native.wait_text("example.com");
        let tab = native.tab.unwrap();
        // The view's part taken by the test.
        let view = native.page().unwrap().0.to_string();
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
        native.went(moved);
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
            c.page().is_some_and(|(_, at)| at.ends_with("/next"))
        });
        assert_eq!(page().trim(), "https://example.com/next");
        // Its tab closed from behind another, its page is over.
        server.ok(&["new-tab"]);
        native.wait("another tab", |c| c.tab.is_some_and(|t| t != tab));
        let has_page = |c: &NativeClient| c.panes.iter().any(|p| p.page.is_some());
        assert!(has_page(&native));
        server.ok(&["kill-tab", "-t", &named]);
        native.wait("no page", |c| !has_page(c));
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
            native.wait("the page", |c| c.page().is_some());
            native.wait_text("example.com");
            native.settle();
            let view = native.page().unwrap().0;
            server.ok(&["send-keys", "-t", &view.to_string(), "M-z"]);
            std::thread::sleep(Duration::from_millis(700) * common::patience());
            native.settle();
            assert!(native.page().is_some_and(|p| p.0 == view), "closed");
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
            assert!(native.page().is_some_and(|p| p.0 == view), "closed");
        }
    }

    /// The app makes the room a terminal would need spare beside its pane.
    #[test]
    fn a_page_opens_beside_the_apps_pane_whatever_a_terminals_room() {
        let server =
            TestServer::start_with_settings(r#"{"browser_view": true, "lone_pane_width": "off"}"#);
        let calls = stand_in_chrome(&server);
        let mut native = NativeClient::attach(&server, 220, 40);
        native.wait_text("$");
        let pane = native.pane.unwrap();
        native.settle();
        let (code, out, err) =
            server.typed_in(&pane.to_string(), &["browse-open", "https://example.com/"]);
        assert_eq!(code, 0, "{out}{err}");
        native.wait("the page beside", |c| {
            let page = c.page().map(|p| p.0);
            page.is_some_and(|page| c.shown() == [pane, page])
        });
        assert_eq!(native.pane, Some(pane), "the keys stay");
        // Asked for by you, beside a split of yours too.
        server.ok(&["kill-pane", "-t", &native.page().unwrap().0.to_string()]);
        native.wait("it gone", |c| c.shown() == [pane]);
        native.run("split-right");
        native.wait("a split", |c| c.shown().len() == 2 && c.pane != Some(pane));
        native.settle();
        native.run("browse-new");
        native.wait("a third pane", |c| c.shown().len() == 3 && c.has(pane));
        assert_eq!(*calls.lock().unwrap(), []);
    }

    #[test]
    fn a_page_opened_in_a_tab_behind_starts_no_chrome_for_the_app() {
        let server =
            TestServer::start_with_settings(r#"{"browser_view": true, "lone_pane_width": "100"}"#);
        let calls = stand_in_chrome(&server);
        let mut native = NativeClient::attach(&server, 220, 40);
        native.wait_text("$");
        let tab = native.tab.unwrap();
        let pane = first_pane(&server)["id"].as_str().unwrap().to_string();
        server.ok(&["new-tab"]);
        native.wait("another tab", |c| c.tab.is_some_and(|t| t != tab));
        let (code, out, err) = server.typed_in(&pane, &["browse-open", "https://example.com/"]);
        assert_eq!(code, 0, "{out}{err}");
        std::thread::sleep(Duration::from_millis(1500) * common::patience());
        server.ok(&["select-tab", "-t", &tab.to_string()]);
        native.wait("the page", |c| c.page().is_some());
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
        native.wait("the page", |c| c.page().is_some());
        let view = native.page().unwrap().0;
        native.act_on("end-pane", view, &[]);
        native.wait("no page", |c| c.page().is_none());
        native.wait("its pane alone", |c| c.shown().len() == 1);
    }

    #[test]
    fn a_view_opened_for_a_native_client_alone_starts_no_chrome() {
        let server =
            TestServer::start_with_settings(r#"{"browser_view": true, "lone_pane_width": "100"}"#);
        let calls = stand_in_chrome(&server);
        let mut native = NativeClient::attach(&server, 220, 40);
        native.wait_text("$");
        browse(&server, "https://example.com/");
        native.wait("the page", |c| c.page().is_some());
        // Its address bar says where it is, not that it is loading.
        native.wait_text("example.com");
        native.settle();
        assert!(!native.lines().concat().contains("Loading"));
        // The app's request, which no Chrome counts, is as it says it.
        native.went("https://example.com/");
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
        let tab = native.tab.unwrap();
        let view = native.page().unwrap().0;
        native.act_on("go-to-page", view, &[("address", "https://example.org/")]);
        native.wait("that page", |c| shows(c, "https://example.org/"));
        native.went("https://example.org/");
        native.wait("that page counted", |_| counted("example.org") > 0);
        native.settle();
        std::thread::sleep(Duration::from_millis(300) * common::patience());
        assert_eq!(counted("example.org"), 1);
        // Behind another tab, an upgrade starts none either.
        server.ok(&["new-tab"]);
        native.wait("another tab", |c| c.page().is_none());
        let (code, out, err) = server.run(&["upgrade"]);
        assert_eq!(code, 0, "{out}{err}");
        native.wait("the new build's word", |c| c.hellos.len() == 2);
        // The view connects again a second on, and hears of a move made
        // before then.
        let moved = "https://example.com/moved";
        native.say(&FrontendMessage::Page {
            pane: Some(core::PaneId(view.0)),
            address: moved.into(),
        });
        std::thread::sleep(Duration::from_millis(2500) * common::patience());
        assert_eq!(*calls.lock().unwrap(), []);
        server.ok(&["select-tab", "-t", &tab.to_string()]);
        native.wait("the page again", |c| c.page().is_some());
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
        let view = native.page().unwrap().0.to_string();
        server.ok(&["select-pane", "-t", &view]);
        let before = count(&calls, "Page.navigate", moved);
        terminal.send(b"r");
        wait_call(&calls, "Page.navigate", moved, before, &server);
        // So is one that goes while the page is open.
        native.went("https://example.com/gone");
        terminal.wait_text("Chrome stopped answering");
        let address = "https://example.com/again";
        native.went(address);
        wait_call(&calls, "Page.navigate", address, 0, &server);
    }
}

/// The server's part of a key's echo, which the terminal under `cat` makes at
/// once: from the key sent to the pane's screen come back, while everything the
/// app follows is worked out for a workspace of tabs. The server's one task
/// does both, so whatever slows the working out holds up a key typed then.
#[test]
fn a_keys_echo_keeps_to_its_budget_while_what_the_app_follows_changes() {
    const MOST_BUDGET: Duration = Duration::from_millis(8);
    const WORST_BUDGET: Duration = Duration::from_millis(50);
    let server = TestServer::start();
    let mut app = NativeClient::attach_drawing_views(&server, 140, 36);
    app.wait_text("$");
    for _ in 0..12 {
        server.ok(&["new-tab", "-d"]);
    }
    let parts = [Part::Tabs, Part::Prs, Part::Tickets, Part::Views];
    let mut follower = TestFrontend::connect(&server, Frontend::Mac, &parts);
    follower.wait("the views", |m| match m {
        ServerMessage::State { parts, .. } => parts
            .iter()
            .any(|p| matches!(p, Holds::Views { .. }))
            .then_some(()),
        _ => None,
    });
    std::thread::spawn(move || {
        let until = common::deadline(Duration::from_secs(60));
        while follower.wire.next(until).is_some() {}
    });
    // The shell's own editing, which echoes nothing while a program starts, is
    // over once it has run something.
    app.type_text("echo rea''dy; cat\n");
    app.wait_text("ready");
    let pane = app.pane.unwrap();
    let until = common::deadline(Duration::from_secs(20));
    let tab = app.tab.unwrap().to_string();
    let mut rounds = Vec::new();
    loop {
        // Typed without a pause for longer than the views, worked out once a
        // second, take to come round, so whatever holds the task up has a key
        // waiting behind it.
        let typing = std::time::Instant::now() + Duration::from_secs(3);
        let mut took = Vec::new();
        while std::time::Instant::now() < typing {
            let name = format!("name {}", took.len());
            server.ok(&["set", "-t", &tab, "@tab_name", &name]);
            let mut line = String::new();
            for c in 'a'..='z' {
                std::thread::sleep(Duration::from_millis(6));
                line.push(c);
                let typed = std::time::Instant::now();
                app.type_text(&c.to_string());
                app.wait("the echo", |a| {
                    let row = a.grids[&pane].cursor.map(|at| usize::from(at.row));
                    row.is_some_and(|row| a.text_of(pane)[row].trim_end() == line)
                });
                took.push(typed.elapsed());
            }
            app.type_text("\n");
        }
        took.sort();
        let (most, worst) = (took[took.len() / 2], took[took.len() - 1]);
        if most < MOST_BUDGET && worst < WORST_BUDGET {
            return;
        }
        rounds.push((most, worst));
        let now = std::time::Instant::now();
        assert!(now < until, "{rounds:?}\n{}", server.log());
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
    native.wait("the note", |c| c.title().contains("Notes"));
    native.wait_text("First");
    let tabs = |server: &TestServer| server.list()["sessions"][0]["tabs"].clone();
    let before = tabs(&server).as_array().unwrap().len();
    server.ok(&["save"]);
    drop(native);
    server.restart();

    let mut native = NativeClient::attach(&server, 140, 36);
    native.wait("a screen", |c| !c.title().is_empty());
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

/// A tool opened from the app's menu of a tab in another session is put in
/// that tab, not in the one in front there, which stays so.
#[test]
fn a_tool_opened_on_another_sessions_tab_is_in_that_tab() {
    let server = TestServer::start();
    common::stand_in::lazygit(&server.home.join("bin"));
    let mut native = NativeClient::attach_drawing_views(&server, 160, 40);
    native.wait_text("$");
    let mut terminal = TestClient::attach(&server.socket(), Some("side"), 100, 30);
    terminal.wait_text("$");
    let made = server.ok(&["new-tab", "-d", "-s", "side"]);
    let its_id = made.split_whitespace().next().unwrap().to_string();
    let tab: u32 = its_id[1..].parse().unwrap();
    native.settle();
    let mut mac = TestFrontend::connect(&server, Frontend::Mac, &[]);
    let on = Target::Tab {
        tab: core::TabId(tab),
    };
    let done = mac.run("open-lazygit", on, &[]);
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    native.wait("the app at its tab", |c| c.tab == Some(TabId(tab)));
    let sessions = server.list()["sessions"].as_array().unwrap().clone();
    let tabs = sessions.iter().flat_map(|s| s["tabs"].as_array().unwrap());
    let with_it: Vec<_> = tabs
        .filter(|t| {
            let mut panes = t["panes"].as_array().unwrap().iter();
            panes.any(|p| p["options"]["@in_place"] == "lazygit")
        })
        .collect();
    assert_eq!(with_it.len(), 1, "{sessions:?}");
    assert_eq!(with_it[0]["id"], its_id.as_str());
    assert_eq!(with_it[0]["current"], false);
}
