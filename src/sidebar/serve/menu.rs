//! The sidebar's right click (new with the Rust port, after mission
//! control's in src/mission/serve.rs): a menu by the click for what is
//! under it. On a tab, the tab's menu as mission control's Tabs view opens
//! it on its card, with peeking at it first and chosen, since a right click
//! peeked before it opened a menu; on a notification, its own menu, as the
//! Notifications window opens it; anywhere else, the sidebar's own menu:
//! a new tab, the repository filter, the notifications, with folding or
//! unfolding first on a group's heading or the notifications'. It follows Settings' "Click in menus", off
//! leaving a right click on a tab the peek it was. `m` in the sidebar and
//! the context-menu key (S-F10) open the same menu for the cursor's row,
//! beside it, whatever that setting says, since a key is no click. On ←
//! or →, the whole trail of tabs visited (board 58), any step one choice
//! away; on ⊞, mission control's views by group (board 60). The sidebar's own
//! menu has "Use the default width" once its edge was dragged or the pane
//! resize keys gave it a width of its own.

use super::super::model::{self, Rules, Stage};
use super::super::render::{self, Owner};
use crate::extras::commands::{NOTIFICATIONS, SIDEBAR_ALL, SIDEBAR_REPO};
use crate::mission::TabMenuFrom;
use crate::mux::TabId;
use crate::mux::keys::Action;
use crate::mux::server::{ClientId, Server};
use crate::settings;
use crate::settings::Key;
use crate::sidebar::text::{self, width};

use crate::ui::kit::Mark;

/// What the sidebar's own menu does.
enum Act {
    Fold(Stage, bool),
    FoldNotices(bool),
    Run(Action),
    DismissAll,
    /// The sidebar's own width cleared, sidebar.json's again.
    DefaultWidth,
}

impl Server {
    /// A right press in the sidebar, on `owner` (none on a blank row or the
    /// line under the tabs).
    pub(super) fn sidebar_right_press(
        &mut self,
        client: ClientId,
        session: &str,
        owner: Option<Owner>,
    ) {
        if !settings::is_on(Key::MENU_MOUSE) {
            if let Some(Owner::Tab(t)) = owner {
                self.sidebar_peek(client, t);
            }
            return;
        }
        self.sidebar_menu(client, session, owner, TabMenuFrom::SidebarPeek, false);
    }

    /// `m`, the context-menu key, Space or Enter with the focus in the
    /// sidebar: the menu a right click on the cursor's row would open,
    /// beside that row, a tab's with `from` choosing its first row. A
    /// cursor on a tab the sidebar doesn't list (filtered out, or under a
    /// folded group) is on no row, so the sidebar's own menu opens.
    pub(super) fn sidebar_menu_key(&mut self, client: ClientId, session: &str, from: TabMenuFrom) {
        let Some(here) = self.session(session).map(|s| s.current) else {
            return;
        };
        // In select mode, the selection's menu, as m opens there.
        let selecting = settings::is_on(Key::SIDEBAR_SELECT)
            && self
                .sidebar
                .sides
                .get(session)
                .is_some_and(|s| s.select.is_some());
        if selecting {
            self.sidebar_select_menu(client, session);
            return;
        }
        let cursor = self
            .sidebar
            .sides
            .get(session)
            .and_then(|s| s.cursor.clone())
            .unwrap_or(Owner::Tab(here));
        let owner = match cursor {
            Owner::Tab(t) if !self.sidebar_order(session).contains(&t) => None,
            other => Some(other),
        };
        let row = self.sidebar.drawn.get(&client).and_then(|d| {
            let on = owner.as_ref()?;
            let i = d
                .owners
                .iter()
                .position(|o| o.as_ref().is_some_and(|o| o.same_row(on)))?;
            Some((d.area.x, d.area.y + u16::try_from(i).ok()?))
        });
        let pressed = self.clients.get_mut(&client).map(|c| &mut c.pressed_at);
        let Some(pressed) = pressed else {
            return;
        };
        let before = std::mem::replace(pressed, row);
        self.sidebar_menu(client, session, owner, from, true);
        if let Some(c) = self.clients.get_mut(&client) {
            c.pressed_at = before;
        }
    }

    /// `by_key`: opened for the cursor's row rather than by a click.
    fn sidebar_menu(
        &mut self,
        client: ClientId,
        session: &str,
        owner: Option<Owner>,
        from: TabMenuFrom,
        by_key: bool,
    ) {
        match owner {
            Some(Owner::Tab(t)) => self.sidebar_tab_menu(client, t, from),
            Some(notice @ Owner::Notice { .. }) => {
                self.sidebar_notice_menu(client, &notice, by_key);
            }
            Some(Owner::Back | Owner::Forward) => self.sidebar_trail_menu(client, session),
            Some(Owner::Mission) => self.sidebar_views_menu(client),
            // The health light's mark: the box of what stopped, as Enter opens.
            Some(Owner::Health) => self.health_box(client),
            other => self.sidebar_own_menu(client, session, other),
        }
    }

    fn sidebar_tab_menu(&mut self, client: ClientId, tab: TabId, from: TabMenuFrom) {
        let Some(model) = self.sidebar_all_tabs().into_iter().find(|t| t.id == tab) else {
            return;
        };
        self.tab_menu(client, &model, None, from);
    }

    /// A notification's menu, the one the Notifications window and mission
    /// control's view open for it; a row standing for several of a kind
    /// (the landings) opens the newest's, which its line shows
    /// (`notices::summary`), as `sidebar_open_notice` leads to it.
    fn sidebar_notice_menu(&mut self, client: ClientId, owner: &Owner, by_key: bool) {
        // By source with the Notifications window off, a line's menu is
        // what Enter on it opens: its source's heading's, or its only
        // notification's.
        if settings::is_on(Key::NOTICES_GROUPED) && !settings::is_on(Key::NOTICE_LIST) {
            self.sidebar_open_notice_as(client, owner, true);
            return;
        }
        // By source, a key's menu, and a click's on the cursor's own line
        // while the sidebar has the focus and so shows it chosen,
        // is for the notification chosen in the window, as Enter opens it;
        // a click's on another line for the notification that line shows.
        let cursor = self
            .clients
            .get(&client)
            .and_then(|c| self.sidebar.sides.get(&c.session))
            .filter(|s| s.focused && settings::is_on(Key::NOTICES_GROUPED))
            .and_then(|s| s.cursor.clone())
            .filter(|c| c.same_row(owner));
        let on_the_cursor = cursor.is_some();
        let owner = &self.notice_line_now(cursor.as_ref().unwrap_or(owner));
        let owner = &if settings::is_on(Key::NOTICES_GROUPED) && !by_key && !on_the_cursor {
            self.sidebar_notices()
                .into_iter()
                .find(|n| n.owner.same_row(owner))
                .map_or(owner.clone(), |n| n.owner)
        } else {
            owner.clone()
        };
        let Owner::Notice { source, .. } = owner else {
            return;
        };
        // A source's line names its newest itself.
        let shows_the_newest = source == "landed" && !settings::is_on(Key::NOTICES_GROUPED);
        let entries = self.notice_entries();
        let found = if shows_the_newest {
            entries.iter().rfind(|(o, _)| o.same_row(owner))
        } else {
            entries.iter().find(|(o, _)| o == owner)
        };
        let Some((Owner::Notice { source, .. }, item)) = found else {
            return;
        };
        let mut item = item.clone();
        item.id = format!("{source}\t{}", item.id);
        self.notice_menu(client, item);
    }

    /// The whole trail of places a session visited, as board 58 draws it:
    /// the forward ones furthest first, the place you are on marked "you
    /// are here", then the back ones nearest first, each a tab's mark,
    /// number and name or a view's ⊞ and title, with its steps away at the
    /// right; a choice goes straight there, as that many steps would.
    pub(crate) fn sidebar_trail_menu(&mut self, client: ClientId, session: &str) {
        // Mission control closed by the click that opened it is a step
        // already, so the menu's steps are the ones a choice takes.
        self.trail_settle(client);
        let Some((current, (back, forward))) = self.session(session).map(|s| {
            let here = s.trail.here(s.current);
            let steps = s.trail.steps(&here, crate::mux::server::place_usable);
            (here, steps)
        }) else {
            return;
        };
        let Some(s) = self.session(session) else {
            return;
        };
        let r = Rules::now();
        // How wide a tab's mark, number and name may be, so the widest row,
        // with "you are here" after it, fits the menu on this screen.
        const HERE: &str = "you are here";
        let cols = self
            .clients
            .get(&client)
            .map_or(80, |c| usize::from(c.cols));
        let room = crate::ui::menu::label_room(cols).saturating_sub(3 + width(HERE));
        let name = |p: &crate::mux::trail::Place| {
            let words = match self.going_model(s, p)? {
                render::Going::Tab(m) => {
                    let mark = Mark::of_badge(model::badge_state(&m, &r)).look().0;
                    format!("{mark} {} {}", m.index, m.name)
                }
                render::Going::View(title) => format!("⊞ {title}"),
            };
            // Cut so its steps away stay in the menu's width whatever the
            // tab's title.
            Some(text::cut(&words, room))
        };
        // Each row: its words, its steps away, and where a choice goes
        // (back or not, and how many steps).
        type Row = (String, String, Option<(bool, usize)>);
        let mut rows: Vec<Row> = Vec::new();
        for (t, n) in forward.iter().rev() {
            if let Some(words) = name(t) {
                rows.push((words, format!("→ {n}"), Some((false, *n))));
            }
        }
        let here = rows.len();
        rows.push((name(&current).unwrap_or_default(), HERE.into(), None));
        for (t, n) in &back {
            if let Some(words) = name(t) {
                rows.push((words, format!("← {n}"), Some((true, *n))));
            }
        }
        let left = rows.iter().map(|(w, _, _)| width(w)).max().unwrap_or(0);
        let labels: Vec<String> = rows
            .iter()
            .map(|(w, steps, _)| format!("{w}{}   {steps}", " ".repeat(left - width(w))))
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        // The step back is chosen as it opens, else the tab you are on.
        let at = if back.is_empty() { here } else { here + 1 };
        let menu = crate::ui::Menu::of("Back and forward", &labels).at(at);
        let session = session.to_string();
        self.choose(client, menu, move |server, _, chose| {
            if let Some((back, n)) = chose.and_then(|i| rows.get(i)).and_then(|(_, _, go)| *go) {
                // As M-{ and M-} do: out of the sidebar, onto the tab.
                server.sidebar_leave(&session);
                server.trail_step(client, back, n);
            }
        });
    }

    /// Mission control's views by group, as board 60 draws them: each
    /// view that is on under Work, Code, Day and System, the Tabs view
    /// with the tabs that need you; a choice opens mission control on it.
    pub(crate) fn sidebar_views_menu(&mut self, client: ClientId) {
        let needs = self
            .clients
            .get(&client)
            .map(|c| c.session.clone())
            .map_or(0, |s| {
                model::needs_you(&self.sidebar_tabs(&s), &Rules::now()).len()
            });
        let views = self.mission_view_list();
        let mut rows: Vec<(String, String, Option<String>)> = Vec::new();
        let mut group = None;
        for (g, title, slug, count) in views {
            use crate::mission::views::Group;
            let head = if group == Some(g) { "" } else { g.name() };
            group = Some(g);
            // The tabs that need you, and how many the views of your code
            // and your day hold.
            let fact = match slug.as_deref() {
                None if needs > 0 => format!("{needs} need you"),
                Some(_) if count > 0 && matches!(g, Group::Code | Group::Day) => count.to_string(),
                _ => String::new(),
            };
            rows.push((format!("{head:<7} {title}"), fact, slug));
        }
        let left = rows.iter().map(|(w, _, _)| width(w)).max().unwrap_or(0);
        let labels: Vec<String> = rows
            .iter()
            .map(|(w, fact, _)| {
                if fact.is_empty() {
                    w.clone()
                } else {
                    format!("{w}{}   {fact}", " ".repeat(left - width(w)))
                }
            })
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let menu = crate::ui::Menu::of("Mission control", &labels);
        self.choose(client, menu, move |server, client, chose| {
            let Some((_, _, slug)) = chose.and_then(|i| rows.into_iter().nth(i)) else {
                return;
            };
            let how = match slug {
                None => crate::mission::Opening::Tabs,
                Some(s) if s == "settings" => crate::mission::Opening::Settings,
                Some(s) => crate::mission::Opening::View(s),
            };
            if let Some(session) = server.clients.get(&client).map(|c| c.session.clone()) {
                server.sidebar_leave(&session);
            }
            server.open_mission(client, how);
        });
    }

    /// The sidebar's own menu, each option what its palette command does;
    /// on a group's heading or the notifications', folding or unfolding it
    /// first, as a click on it does.
    fn sidebar_own_menu(&mut self, client: ClientId, session: &str, on: Option<Owner>) {
        let mut list: Vec<(String, Act)> = Vec::new();
        match on {
            Some(Owner::Group(stage)) => {
                let folded = self.sidebar_group_folded(session, stage);
                let verb = if folded { "Unfold" } else { "Fold" };
                list.push((
                    format!("{verb} {}", stage.title()),
                    Act::Fold(stage, !folded),
                ));
            }
            Some(Owner::Notices) => {
                let folded = self
                    .sidebar
                    .sides
                    .get(session)
                    .is_some_and(|s| s.notices_folded);
                list.push(if folded {
                    ("Unfold the notifications".into(), Act::FoldNotices(false))
                } else {
                    ("Fold the notifications".into(), Act::FoldNotices(true))
                });
            }
            _ => {}
        }
        list.push(("New tab".into(), Act::Run(Action::NewTab)));
        if settings::is_on(Key::SIDEBAR_REPO_FILTER) {
            list.push((
                "Filter the sidebar to a repository…".into(),
                Act::Run(Action::part(SIDEBAR_REPO)),
            ));
            if self.sidebar_repo(session).is_some() {
                list.push((
                    "Show every repository".into(),
                    Act::Run(Action::part(SIDEBAR_ALL)),
                ));
            }
        }
        if !self.sidebar_notices().is_empty() {
            list.push((
                "Go to the notifications".into(),
                Act::Run(Action::part(NOTIFICATIONS)),
            ));
            list.push(("Dismiss every notification shown".into(), Act::DismissAll));
        }
        // A sidebar given a width of its own (a drag of its edge, the
        // resize keys) can take sidebar.json's again.
        let has_own_width = self
            .session(session)
            .is_some_and(|s| s.sidebar_width.is_some());
        if has_own_width && settings::is_on(Key::SIDEBAR_RESIZE) {
            list.push(("Use the default width".into(), Act::DefaultWidth));
        }
        let labels: Vec<&str> = list.iter().map(|(l, _)| l.as_str()).collect();
        let menu = crate::ui::Menu::of("Sidebar", &labels);
        let session = session.to_string();
        self.choose(client, menu, move |server, client, chose| {
            let Some((_, act)) = chose.and_then(|i| list.into_iter().nth(i)) else {
                return;
            };
            match act {
                Act::Fold(stage, fold) => {
                    if !fold {
                        server.sidebar_enter(&session, Some(Owner::Group(stage)));
                    }
                    server.sidebar_fold(&session, stage, fold);
                }
                Act::FoldNotices(fold) => server.sidebar_fold_notices(&session, fold),
                Act::Run(action) => server.act(client, action),
                // A width kept with sidebar_resize turned off since the menu
                // opened stays for when it is on again.
                Act::DefaultWidth if !settings::is_on(Key::SIDEBAR_RESIZE) => server.say(
                    Some(client),
                    "Resizing the sidebars is off in Settings (sidebar_resize).",
                ),
                Act::DefaultWidth => {
                    server.sidebar_set_width(&session, None);
                    server.say(Some(client), "The sidebar takes the default width again.");
                }
                Act::DismissAll => {
                    match crate::mission::choices::dismiss_all(&server.sidebar_notice_items()) {
                        Some(all) => server.mission_do(client, all, ""),
                        None => server.say(Some(client), "Nothing in the sidebar to dismiss."),
                    }
                }
            }
        });
    }
}
