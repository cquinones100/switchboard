//! The server's side of the extras: each command from its key or the
//! palette, and the keys that change what a key does before the bindings
//! see it (`Extras::key`).
//!
//! What a popup of tmux.conf's asked for is a box over the workspace now
//! (src/ui): a line typed in an `Ask`, a list in a `Picker`, a choice in a
//! `Menu`, what a script printed in a `TextBox`. What reads more than a
//! small file, starts a process or waits on the network (the clipboard, a
//! transcript, git, setup) runs off the server's task (`off_task`) and
//! comes back with the rest of the work, as the keys that start work do
//! (src/work/serve.rs).

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command as Process, Stdio};

use serde_json::Value;

use super::text::{TextBox, Tone};
use super::{Command, OPTION_CHARS, PrTyped, TicketTyped};
use crate::mission::ask::Ask;
use crate::mission::{Mission, Opening, ViewId};
use crate::mux::input::{self, Key, KeyCode, Mods};
use crate::mux::keys::Action;
use crate::mux::part::{Ctx, CtxExt, Part};
use crate::mux::server::ClientId;
use crate::mux::{Direction, PaneId, TabId};
use crate::ui::{Menu, MenuOption, Outcome, PickItem, Picker};
use crate::{paths, platform, settings, util, worktree};

/// What the server keeps for the extras: the clients that pressed `C-w`
/// and wait for h, j, k or l (tmux.conf's `window-nav` key table), and what
/// the server found as it started that the first client to attach is told.
#[derive(Default)]
pub struct Extras {
    pub(crate) nav: HashSet<ClientId>,
    on_attach: Vec<String>,
    /// keys.json's modification time when last read, so a change to it
    /// takes effect on the next tick, as a tmux.conf reload did.
    keys_seen: Option<std::time::SystemTime>,
}

/// When keys.json was last changed, if it is there.
fn keys_modified() -> Option<std::time::SystemTime> {
    std::fs::metadata(paths::config_dir().join("keys.json"))
        .and_then(|m| m.modified())
        .ok()
}

/// What a `~/.config/switchboard/tmux.conf` of your own is told: tmux.conf
/// sourced it last, so your bindings and options won; nothing reads it now,
/// and what took its place is said, rather than its lines being ignored
/// without a word.
const OLD_TMUX_CONF: &str = "~/.config/switchboard/tmux.conf isn't read any more: \
     Switchboard is no longer tmux. Your keys go in ~/.config/switchboard/keys.json \
     (the guide's \"Changing the keys\"), and the workspace's options are in Settings \
     (M-p, then Settings).";

/// What becomes of a key before the bindings see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyFate {
    /// Done with here.
    Taken,
    /// To the pane as it is, past the bindings.
    ToPane,
    /// On to the bindings, as any key.
    Bindings,
}

/// How long the AWS login's pane is, as a share of the pane it is opened
/// beside.
const AWS_PERCENT: u16 = 50;

fn is_off(key: settings::Key) -> bool {
    settings::cached(key) == Some(Value::Bool(false))
}

impl Part for Extras {
    /// Its commands, for the palette and keys.json (`mux::keys::Action`).
    fn commands(&self) -> Vec<crate::mux::keys::Action> {
        crate::extras::Command::all()
            .into_iter()
            .map(crate::mux::keys::Action::Extra)
            .collect()
    }

    fn run(
        &mut self,
        ctx: &mut dyn Ctx,
        client: crate::mux::server::ClientId,
        action: crate::mux::keys::Action,
        pane: Option<crate::mux::PaneId>,
    ) {
        if let crate::mux::keys::Action::Extra(command) = action {
            self.command(ctx, client, command, pane);
        }
    }

    fn name(&self) -> &'static str {
        "the rest of the keys"
    }
}

impl Extras {
    /// A key before the bindings: `C-w`'s next key, Alt-arrows with
    /// pane_arrows off, and the characters Option types where it isn't
    /// Alt, which bring their tip once and go on to the pane.
    pub fn key(&mut self, ctx: &mut dyn Ctx, client: ClientId, key: Key) -> KeyFate {
        if self.nav.remove(&client) {
            let dir = match key.code {
                KeyCode::Char('h') => Some(Direction::Left),
                KeyCode::Char('j') => Some(Direction::Down),
                KeyCode::Char('k') => Some(Direction::Up),
                KeyCode::Char('l') => Some(Direction::Right),
                _ => None,
            };
            if let Some(dir) = dir.filter(|_| key.mods.is_empty()) {
                ctx.act(client, Action::SelectPane(dir));
                return KeyFate::Taken;
            }
            // C-w twice: the pane gets one, which tmux.conf left no way to
            // send. Any other key goes on as if C-w hadn't been pressed, as
            // tmux tried a key its table lacked in the root table.
            if is_pane_nav(&key) {
                return KeyFate::ToPane;
            }
        }
        let arrow = matches!(
            key.code,
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
        );
        // The diff and Notes take them too, moving between their own windows
        // first, as tmux.conf's is_vim passed them on to Neovim.
        if arrow
            && key.mods == Mods::ALT
            && matches!(ctx.bindings().root.get(&key), Some(Action::SelectPane(_)))
            && (is_off(settings::Key::PANE_ARROWS)
                || Self::pane_takes_keys(ctx, client, ctx.current_pane(client), false))
        {
            return KeyFate::ToPane;
        }
        // The pane resize keys left and right reach a diff or Notes that marked its
        // pane with them (`@resize_keys`), which moves its list's edge
        // while the list has the keys and otherwise hands the key back
        // (`press resize-left-5`), the divider moving as before; known by
        // its mark and the diff still running there, whatever its program
        // is named. Not while the sidebar has the keys. Never easy
        // mode's Cmd chords, which reach only a pane that takes them.
        if matches!(
            ctx.bindings().root.get(&key),
            Some(Action::Resize(Direction::Left | Direction::Right, _))
        ) && !crate::mux::passthrough::is_cmd_key(&key)
            && !ctx
                .clients()
                .get(&client)
                .is_some_and(|c| ctx.sidebar_focused(&c.session))
            && Self::takes_resize_key(
                ctx,
                ctx.current_pane(client),
                &key,
                ctx.bindings().root.get(&key),
            )
        {
            // Counted as the bound key it is, as the bindings count one.
            ctx.part_mut::<crate::usage::Usage>()
                .count_key(&key.notation());
            return KeyFate::ToPane;
        }
        // M-T showing the title (reopen_tab_key off) with the tab_title
        // setting off too reaches the pane as it is.
        let shows_title = ctx.bindings().root.get(&key).is_some_and(|a| {
            a.clone().pressed(!is_off(settings::Key::REOPEN_TAB_KEY)) == Action::TabTitle
        });
        if shows_title && is_off(settings::Key::TAB_TITLE) {
            return KeyFate::ToPane;
        }
        if let KeyCode::Char(c) = key.code
            && key.mods.is_empty()
            && OPTION_CHARS.contains(&c)
            && !ctx.tip_was_seen("option-alt")
        {
            ctx.tip("option-alt", Some(client));
        }
        KeyFate::Bindings
    }

    /// What the server found as it started, to say to the first client
    /// that attaches: what keys.json has that couldn't be used, and a
    /// tmux.conf of your own it no longer reads.
    pub fn note_at_start(&mut self, keys_problems: &[String]) {
        self.keys_seen = keys_modified();
        if !keys_problems.is_empty() {
            self.on_attach.push(format!(
                "Some of ~/.config/switchboard/keys.json couldn't be used:\n\n{}",
                keys_problems.join("\n")
            ));
        }
        if paths::config_dir().join("tmux.conf").exists() {
            self.on_attach.push(OLD_TMUX_CONF.to_string());
        }
    }

    /// Reads keys.json again when it has changed (or gone) since it was
    /// last read, and says what of it couldn't be used.
    pub fn reload_keys_if_changed(&mut self, ctx: &mut dyn Ctx) {
        let seen = keys_modified();
        if seen == self.keys_seen {
            return;
        }
        self.keys_seen = seen;
        let (bindings, problems) = crate::mux::keys::Bindings::load();
        ctx.set_bindings(bindings);
        if !problems.is_empty() {
            ctx.say_for(
                None,
                &format!(
                    "Some of ~/.config/switchboard/keys.json couldn't be used:\n\n{}",
                    problems.join("\n")
                ),
                20,
            );
        }
    }

    /// Something to say to the next client to attach, when none is.
    pub fn say_on_attach(&mut self, text: String) {
        self.on_attach.push(text);
    }

    /// A client attached: what the server had to say as it started, said.
    pub fn attached(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let notes = std::mem::take(&mut self.on_attach);
        if !notes.is_empty() {
            ctx.say_for(Some(client), &notes.join("\n\n"), 20);
        }
    }

    /// A command, from its key or the palette.
    pub fn command(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        command: Command,
        pane: Option<PaneId>,
    ) {
        for (service, key) in [
            ("github", settings::Key::GITHUB),
            ("linear", settings::Key::LINEAR),
        ] {
            if command.tags().contains(&service) && !settings::is_on(key) {
                ctx.with(|p: &mut crate::views::Views, ctx| p.service_off(ctx, client, service));
                return;
            }
        }
        match command {
            Command::RenameTab => {
                if let Some(tab) = Self::client_tab(ctx, client) {
                    ctx.rename_tab(client, tab);
                }
            }
            Command::GoToTab => self.ask_tab_number(ctx, client),
            Command::PaneNav => self.pane_nav(ctx, client, pane),
            Command::Mission(view) => self.mission_view(ctx, client, view),
            Command::Notifications => self.go_to_notifications(ctx, client),
            Command::Habits => {
                let lines = ctx.part::<crate::usage::Usage>().habits_report(ctx);
                ctx.open(
                    client,
                    Box::new(TextBox::new("How you use Switchboard", lines)),
                    None,
                );
            }
            Command::SendReply => self.send_reply(ctx, client),
            Command::UpdateMain => self.update_main(ctx, client, pane),
            Command::UpdateTarget => self.update_target(ctx, client, pane),
            Command::CheckSetup => self.run_setup(
                ctx,
                client,
                "Switchboard setup, checked",
                vec!["setup".into(), "--check".into()],
            ),
            Command::SetupPart => self.setup_part(ctx, client),
            Command::OpenPrNumber => self.open_pr_number(ctx, client, pane),
            Command::OpenTicketId => self.open_ticket_id_typed(ctx, client, pane),
            Command::AwsLogin => {
                if let Some(pane) = pane {
                    ctx.with(|p: &mut crate::views::Views, ctx| {
                        p.open_beside(
                            ctx,
                            pane,
                            "@aws_login",
                            vec!["aws-login".into()],
                            AWS_PERCENT,
                        )
                    });
                }
            }
            // With the view off, M-/ is the pane's.
            Command::Keys if is_off(settings::Key::VIEW_KEYS) => {
                self.key_back_to_pane(ctx, client, &Action::Extra(command));
            }
            Command::Keys => ctx.open_mission(client, Opening::View("keys".into())),
            // With the filter off, M-R is the pane's.
            Command::SidebarRepo if is_off(settings::Key::SIDEBAR_REPO_FILTER) => {
                self.key_back_to_pane(ctx, client, &Action::Extra(command));
            }
            Command::SidebarAll if is_off(settings::Key::SIDEBAR_REPO_FILTER) => {
                ctx.say(
                    Some(client),
                    "The sidebar repository filter is off in Settings (sidebar_repo_filter).",
                );
            }
            Command::SidebarRepo => ctx.sidebar_pick_repo(client),
            Command::SidebarSelect if is_off(settings::Key::SIDEBAR_SELECT) => {
                ctx.say(
                    Some(client),
                    "Selecting several tabs is off in Settings (sidebar_select).",
                );
            }
            Command::SidebarSelect => ctx.sidebar_select_start(client),
            Command::TabTrail => {
                if let Some(session) = ctx.clients().get(&client).map(|c| c.session.clone()) {
                    ctx.sidebar_trail_menu(client, &session);
                }
            }
            Command::MissionViews => ctx.sidebar_views_menu(client),
            Command::DefaultWidth => {
                let tab = Self::client_tab(ctx, client).filter(|t| ctx.own_width(*t).is_some());
                if let Some(tab) = tab {
                    ctx.set_own_width(tab, None);
                }
                let words = if tab.is_some() {
                    "This tab takes the default width again."
                } else {
                    "This tab already takes the default width."
                };
                ctx.say(Some(client), words);
            }
            Command::SidebarDefaultWidth => {
                // A width kept with sidebar_resize off stays for when it is
                // on again.
                let session = ctx.clients().get(&client).map(|c| c.session.clone());
                let words = if !settings::is_on(settings::Key::SIDEBAR_RESIZE) {
                    "Resizing the sidebars is off in Settings (sidebar_resize)."
                } else if session.is_some_and(|name| ctx.sidebar_set_width(&name, None)) {
                    "The sidebar takes the default width again."
                } else {
                    "The sidebar already takes the default width."
                };
                ctx.say(Some(client), words);
            }
            Command::SidebarAll => {
                if let Some(session) = ctx.clients().get(&client).map(|c| c.session.clone()) {
                    ctx.sidebar_set_repo(&session, None);
                    ctx.say(Some(client), "Sidebar: every repository");
                }
            }
        }
    }

    /// A key whose setting is off reaches the pane in front as it is, as
    /// tmux.conf's `send-keys` gave it back: the key pressed alone that is
    /// bound to `action`.
    pub fn key_back_to_pane(&mut self, ctx: &mut dyn Ctx, client: ClientId, action: &Action) {
        let mut keys: Vec<Key> = ctx
            .bindings()
            .root
            .iter()
            .filter(|(_, a)| *a == action)
            .map(|(k, _)| *k)
            .collect();
        keys.sort_by_key(Key::notation);
        if let (Some(key), Some(pane)) = (keys.first().copied(), ctx.current_pane(client)) {
            self.key_to_pane(ctx, pane, key);
        }
    }

    /// The tab in front in the client's session.
    fn client_tab(ctx: &dyn Ctx, client: ClientId) -> Option<TabId> {
        let session = &ctx.clients().get(&client)?.session;
        Some(ctx.session(session)?.current)
    }

    /// A pane's own directory (never its tab's `@tab_dir`, someone else's
    /// PR, since a tab may start in it), your home when it can't be read.
    fn dir_or_home(ctx: &dyn Ctx, pane: Option<PaneId>) -> PathBuf {
        pane.and_then(|p| ctx.pane_own_dir(p))
            .unwrap_or_else(paths::home)
    }

    /// Writes a key to a pane as the program there reads it.
    fn key_to_pane(&mut self, ctx: &mut dyn Ctx, pane: PaneId, key: Key) {
        if let Some(slot) = ctx.pane_mut(pane) {
            let bytes = input::encode_key(&key, &slot.pane.modes());
            let _ = slot.pane.write(&bytes);
        }
    }

    // ── A tab by number and C-w ───────────────────────────────────────────────────────

    /// M-p's Go to a tab by number: its number typed, and that tab (tab-goto.sh).
    fn ask_tab_number(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let ask = Ask::new("Go to tab", "Its number, for the tabs past 9.");
        ctx.open(
            client,
            Box::new(ask),
            Some(Box::new(|server: &mut dyn Ctx, client, outcome| {
                let Outcome::Picked(p) = outcome else {
                    return;
                };
                let Some(n) = super::tab_number(&p.value) else {
                    // 0 is a number, of no tab, as tab-goto.sh said.
                    let said = if p.value.trim() == "0" {
                        "There is no tab 0.".to_string()
                    } else {
                        format!("Not a tab number: {}", p.value)
                    };
                    server.say(Some(client), &said);
                    return;
                };
                if server.tab_numbered(n).is_none() {
                    server.say(Some(client), &format!("There is no tab {n}."));
                    return;
                }
                server.act(client, Action::SelectTab(n));
            })),
        );
    }

    /// Whether the pane in front takes `C-w` itself (Vim, the diff, Notes),
    /// or with `vim` false the M-arrows (the diff, Notes), with the sidebar
    /// not holding the focus.
    fn pane_takes_keys(ctx: &dyn Ctx, client: ClientId, pane: Option<PaneId>, vim: bool) -> bool {
        let sidebar = ctx
            .clients()
            .get(&client)
            .is_some_and(|c| ctx.sidebar_focused(&c.session));
        let Some(slot) = pane.and_then(|p| ctx.pane(p)).filter(|_| !sidebar) else {
            return false;
        };
        if vim
            && slot
                .pane
                .foreground_command()
                .is_some_and(|c| super::is_vim(&c))
        {
            return true;
        }
        let args = slot.pane.foreground_args().unwrap_or_default();
        super::takes_pane_keys(&args)
    }

    /// Whether a pane's diff or Notes takes this pane resize key: one it listed as
    /// it started (`@resize_keys`, `keys:` and each key with its columns,
    /// `C-M-S-h=-5`), still bound to those columns (`bound`), so a key
    /// rebound in keys.json since does what it is bound to now; which a diff
    /// from a build before it took them (still running after an upgrade)
    /// never did. Never a pane scrolled back in copy mode, which takes its
    /// keys in the program's place, nor a Ctrl chord with Shift on a
    /// character sent to a pane that didn't ask for keys whole (the CSI u
    /// form), which arrives without its Shift, so the diff couldn't tell it
    /// from a key of its own.
    fn takes_resize_key(
        ctx: &dyn Ctx,
        pane: Option<PaneId>,
        key: &Key,
        bound: Option<&Action>,
    ) -> bool {
        let columns = match bound {
            Some(Action::Resize(Direction::Left, n)) => -i32::from(*n),
            Some(Action::Resize(Direction::Right, n)) => i32::from(*n),
            _ => return false,
        };
        let Some(slot) = pane.and_then(|p| ctx.pane(p)) else {
            return false;
        };
        if slot.copy.is_some() {
            return false;
        }
        let normal = key.normalized();
        let listed = slot
            .opts
            .get("@resize_keys")
            .and_then(|listed| listed.strip_prefix("keys:"))
            .is_some_and(|listed| {
                listed.split(' ').any(|entry| {
                    entry.rsplit_once('=').is_some_and(|(notation, by)| {
                        by.parse::<i32>() == Ok(columns)
                            && Key::parse(notation).is_some_and(|k| k.normalized() == normal)
                    })
                })
            });
        if !listed {
            return false;
        }
        let loses_shift_the_old_way =
            normal.mods.ctrl && normal.mods.shift && matches!(normal.code, KeyCode::Char(_));
        let sent_whole = input::encode_key(key, &slot.pane.modes()).ends_with(b"u");
        if loses_shift_the_old_way && !sent_whole {
            return false;
        }
        // The diff still running there (this server's own program, as M-d
        // starts it, or one named switchboard, a versioned build's name
        // included, with `diff` its second word, never `git diff`), so a
        // mark left by a diff that ended without taking it back passes
        // nothing to what replaced it; asked last, only of a pane marked,
        // as the M-arrows ask it.
        slot.pane.foreground_args().is_some_and(|args| {
            let ours = args.first().is_some_and(|program| {
                let name = program.rsplit('/').next().unwrap_or(program);
                name.starts_with("switchboard")
                    || crate::util::exe().is_ok_and(|exe| exe.as_os_str() == program.as_str())
            });
            // The diff, or Notes while Settings' notes_resize is on, with
            // which off Notes takes the keys as no resize of its own.
            // Notes started by its link (`notes`, src/main.rs) counts too.
            let app = args.get(1).map(String::as_str);
            let notes_link = args
                .first()
                .is_some_and(|p| p.rsplit('/').next() == Some("notes"));
            let notes = (ours && app == Some("notes")) || notes_link;
            (ours && app == Some("diff")) || (notes && !is_off(settings::Key::NOTES_RESIZE))
        })
    }

    /// C-w: the next key moves between panes, unless Vim, the diff or Notes
    /// is in front, which takes C-w for its own windows, or the
    /// ctrl_w_panes setting is off.
    fn pane_nav(&mut self, ctx: &mut dyn Ctx, client: ClientId, pane: Option<PaneId>) {
        let sidebar = ctx
            .clients()
            .get(&client)
            .is_some_and(|c| ctx.sidebar_focused(&c.session));
        let takes = Self::pane_takes_keys(ctx, client, pane, true);
        if !sidebar && (takes || is_off(settings::Key::CTRL_W_PANES)) {
            if let Some(pane) = pane {
                self.key_to_pane(ctx, pane, ctrl_w());
            }
            return;
        }
        self.nav.insert(client);
    }

    // ── Mission control ─────────────────────────────────────────────────────

    /// Mission control on one of its views; said when that view is off.
    fn mission_view(&mut self, ctx: &mut dyn Ctx, client: ClientId, view: ViewId) {
        if view == ViewId::SETTINGS {
            ctx.open_mission(client, Opening::Settings);
            return;
        }
        // A plugin's view goes by the title its plugin gives it now.
        let slug = match view.plugin_name() {
            Some(name) => ctx
                .part::<crate::usage::Usage>()
                .plugin_views()
                .into_iter()
                .find(|p| p.name == *name)
                .map_or_else(|| view.slug(), |p| p.title.to_lowercase().replace(' ', "-")),
            None => view.slug(),
        };
        ctx.open_mission(client, Opening::View(slug.clone()));
        let shown = ctx
            .clients()
            .get(&client)
            .and_then(|c| c.overlays.find::<Mission>())
            .and_then(|m| m.current().map(|v| v.slug()));
        if shown.as_deref() != Some(slug.as_str()) {
            ctx.mission_note(
                client,
                format!(
                    "{} is off in Settings, so mission control has no view of it.",
                    view.title()
                ),
            );
        }
    }

    /// "Go to the notifications", as `sidebar.sh notices` did: the
    /// sidebar's cursor onto the first of them, which brings the
    /// Notifications window to the front with notice_list on.
    pub(crate) fn go_to_notifications(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        ctx.sidebar_to_notices(client);
    }

    // ── Claude's last reply ─────────────────────────────────────────────────

    /// "Send Claude's last reply to another tab" (reply-send.sh): the reply
    /// read from the tab's transcript, a tab picked, and the reply pasted
    /// into that tab's Claude (its active pane when it runs none; brought
    /// beside a tool standing in its place) without Enter, as a bracketed paste so its line breaks stay in the text, and
    /// that tab brought to the front, to add to it before sending.
    fn send_reply(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some(here) = Self::client_tab(ctx, client) else {
            return;
        };
        let tabs = ctx.sidebar_all_tabs();
        let Some(session) = tabs
            .iter()
            .find(|t| t.id == here)
            .and_then(|t| t.claude.as_ref())
            .map(|c| c.session_id.clone())
        else {
            ctx.say(Some(client), "This tab isn't running Claude.");
            return;
        };
        let others: Vec<PickItem> = tabs
            .iter()
            .filter(|t| t.id != here)
            .map(|t| {
                let label = match t.pr {
                    Some(pr) => format!("#{pr} {}", t.name),
                    None => t.name.clone(),
                };
                PickItem {
                    text: format!("{}  {label}", t.index),
                    tags: t.session.clone(),
                    value: t.id.0.to_string(),
                    ..PickItem::default()
                }
            })
            .collect();
        if others.is_empty() {
            ctx.say(Some(client), "There is no other tab to send it to.");
            return;
        }
        ctx.off_task(
            client,
            move || {
                crate::cmd::claude_reply::transcript_of(&session)
                    .and_then(|f| crate::cmd::claude_reply::last_said(&f))
            },
            move |server, client, reply| {
                let Some(reply) = reply.map(|r| r.trim().to_string()) else {
                    server.say(Some(client), "Claude hasn't replied in this tab yet.");
                    return;
                };
                let preview: String = worktree::one_line(&reply).chars().take(70).collect();
                let picker = Picker::new(format!("Send the last reply to: {preview}…"), others)
                    .named("send-reply")
                    .prompt("send to> ");
                server.about_tab(client, here, move |s| {
                    s.pick(client, picker, move |server, client, picked| {
                        let Some(tab) = picked.and_then(|p| p.value.parse().ok()).map(TabId) else {
                            return;
                        };
                        server.with(|p: &mut crate::extras::Extras, ctx| {
                            p.paste_into_tab(ctx, client, tab, &reply, false)
                        });
                    })
                });
            },
        );
    }

    /// Text pasted into a tab's Claude (its active pane when it runs none),
    /// Enter pressed once the paste has landed when `submit` and the pane
    /// runs Claude (nothing at all while that Claude asks a question, and no
    /// Enter with a draft already in its prompt box), and the tab brought to the front: Claude's last reply
    /// sent here, and an item's "Send it to a tab" and "Paste it into a tab".
    pub(crate) fn paste_into_tab(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        tab: TabId,
        reply: &str,
        submit: bool,
    ) {
        let model = ctx.sidebar_all_tabs().into_iter().find(|t| t.id == tab);
        let Some(model) = model else {
            ctx.say(Some(client), "That tab has closed.");
            return;
        };
        let Some(pane) = model.claude_pane.or(model.active) else {
            return;
        };
        // A Claude behind a tool in its pane's place (the diff, lazygit, a
        // view) comes back beside it first, as the history view brings it,
        // so the reply is pasted where you can see it and add to it.
        if ctx.parked(pane) {
            ctx.unpark_beside(pane);
        }
        if ctx.parked(pane) {
            ctx.say(
                Some(client),
                "That tab's Claude is behind a tool that couldn't make room for it, so nothing was pasted there.",
            );
            return;
        }
        // Enter on a question or a permission prompt would pick its
        // option rather than send the words, so a Claude asking something
        // gets nothing: the tab comes to the front for it to be answered.
        // Asking is waiting on you with options on screen (or Claude's
        // fullscreen view scrolled back over them), as mission
        // control's answers read it, since a numbered list Claude wrote
        // looks like options too; or a permission request auto mode still
        // counts as work until it reaches you (`asked`), whose prompt is
        // on screen meanwhile; or a dialog before its session starts (trust
        // this folder, a new MCP server), which no hook tells of, as the
        // Slack relay's `showing_choice` reads them.
        let auto_mode_asked = ctx.agents().get(pane).is_some_and(|a| a.asked.is_some());
        let dialog = ctx
            .pane(pane)
            .is_some_and(|slot| crate::agent::screen::dialog_in(&slot.pane.text(0)).is_some());
        let asking = submit
            && model.claude_pane.is_some()
            && (dialog
                || (model.state == crate::sidebar::model::TabState::Waiting || auto_mode_asked)
                    && (ctx.prompt_of(tab).is_some()
                        || ctx.pane(pane).is_some_and(|slot| {
                            crate::agent::screen::scrolled_back(&slot.pane.text(0))
                        })));
        // A draft already in its prompt box would go with the words, so
        // they are pasted in unsent, at its cursor as a paste always was, to
        // send together by hand.
        let has_draft = submit
            && model.claude_pane.is_some()
            && ctx.pane(pane).is_some_and(|slot| {
                crate::agent::screen::draft_in(&slot.pane.text(0), &slot.pane.typed_text(0))
                    .is_some()
            });
        let paste = vec![crate::agent::screen::Press::Paste(reply.to_string())];
        if asking {
            ctx.say(
                Some(client),
                "That tab's Claude is asking something, so nothing was sent: answer it, then send it again.",
            );
        } else if model.claude_pane.is_some() {
            let presses = if submit && !has_draft {
                crate::agent::screen::message_presses(reply)
            } else {
                paste
            };
            if has_draft {
                ctx.say(
                    Some(client),
                    "That tab's Claude had a draft, so it was pasted into it without sending: press Enter to send both.",
                );
            }
            // Into Claude's prompt, `i` first in vim's Normal mode.
            ctx.type_into_claude(pane, presses);
        } else {
            ctx.press(pane, paste);
        }
        ctx.select_tab(&model.session, tab);
        ctx.focus_pane(pane);
        // A tab in another session brings this client there, as going to
        // a tab from mission control does.
        if ctx
            .clients()
            .get(&client)
            .is_some_and(|c| c.session != model.session)
        {
            ctx.switch_client(client, &model.session);
        }
    }

    // ── Git and setup ───────────────────────────────────────────────────────

    /// "Update local main to origin's" (update-main.sh), in the pane's
    /// repository: said as it starts, since the fetch takes a while, and
    /// what it did in a box until a key.
    fn update_main(&mut self, ctx: &mut dyn Ctx, client: ClientId, pane: Option<PaneId>) {
        let dir = Self::dir_or_home(ctx, pane);
        ctx.say_for(Some(client), "Updating main from origin…", 60);
        ctx.off_task(
            client,
            move || crate::cmd::update_main::update(&dir),
            |server, client, done| {
                server.close_overlays(client, "message");
                let text = match done {
                    Ok(said) => said,
                    Err(why) => format!("update-main: {why}"),
                };
                server.open(client, Box::new(TextBox::plain("Update main", &text)), None);
            },
        );
    }

    /// "Bring a target branch up to date with the default branch": one of
    /// the pane's repository's local branches, read from git's files off the
    /// server's task, then
    /// the tab running `switchboard update-target` for it in the main clone
    /// (src/cmd/update_target.rs), or the one already running it brought to
    /// the front.
    fn update_target(&mut self, ctx: &mut dyn Ctx, client: ClientId, pane: Option<PaneId>) {
        let dir = Self::dir_or_home(ctx, pane);
        let Some(place) = crate::tabs::git::locate(&dir) else {
            ctx.say(Some(client), "This pane isn't in a git repository.");
            return;
        };
        let Some(root) = place.common_dir.parent().map(PathBuf::from) else {
            return;
        };
        // A repository's refs can be many files, and finding its default
        // branch may read them all: both off the task.
        let common = place.common_dir.clone();
        ctx.off_task(
            client,
            move || {
                let default = crate::tabs::git::default_branch(&common);
                (default, crate::tabs::git::local_branches(&common))
            },
            move |server, client, (default, branches)| {
                let Some(default) = default else {
                    server.say(
                        Some(client),
                        "The repository's default branch isn't known (git remote set-head origin -a).",
                    );
                    return;
                };
                server.with(|p: &mut crate::extras::Extras, ctx| p.pick_update_target(ctx, client, root, default, branches));
            },
        );
    }

    /// The branch to bring up to date, picked from `branches`, then its tab.
    fn pick_update_target(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        root: PathBuf,
        default: String,
        mut branches: Vec<String>,
    ) {
        branches.retain(|b| *b != default);
        branches.sort();
        if branches.is_empty() {
            ctx.say(
                Some(client),
                &format!("This repository has no local branch but {default}."),
            );
            return;
        }
        let items = branches
            .iter()
            .map(|b| PickItem::new(b.clone(), b.clone()))
            .collect();
        let picker = Picker::new(format!("Which branch takes {default}'s work?"), items)
            .named("update-target")
            .prompt("branch> ");
        ctx.pick(client, picker, move |server, client, picked| {
            let Some(branch) = picked.map(|p| p.value) else {
                return;
            };
            use crate::cmd::update_target::{TAB_OPTION, live, tab_command, tab_mark, tab_name};
            let mark = tab_mark(&root, &branch);
            let marked: Vec<TabId> = server
                .tabs()
                .iter()
                .filter(|(_, t)| t.opts.get(TAB_OPTION) == Some(&mark))
                .map(|(id, _)| *id)
                .collect();
            let running = marked.iter().copied().find(|tab| {
                let commands: Vec<String> = server.tabs()[tab]
                    .layout
                    .panes()
                    .into_iter()
                    .filter_map(|p| server.pane(p)?.pane.foreground_command())
                    .collect();
                live(&root, &branch, &commands)
            });
            if let Some(tab) = running {
                server.front(client, &[tab]);
                return;
            }
            for tab in marked {
                if let Some(t) = server.tab_mut(tab) {
                    t.opts.remove(TAB_OPTION);
                }
            }
            let opened = crate::mux::server::Opened::Front;
            if let Some(tab) = server.tab_at_end(client, &root, tab_command(&branch), opened) {
                if let Some(t) = server.tab_mut(tab) {
                    t.opts.insert(TAB_OPTION.into(), mark);
                    t.opts
                        .insert("@tab_name".into(), tab_name(&branch, &default));
                }
                server.dirty_tab(tab);
                server.front(client, &[tab]);
            }
        });
    }

    /// `switchboard <args>` run off the server's task, what it printed shown
    /// in a box titled `title` (repo-update.sh's `run-setup-check` and
    /// `run-setup-part`). It asks nothing: a part named, or `--check`,
    /// never does, and its input is closed, which any question reads as no.
    fn run_setup(&mut self, ctx: &mut dyn Ctx, client: ClientId, title: &str, args: Vec<String>) {
        let title = title.to_string();
        ctx.say_for(Some(client), "Running Switchboard's setup…", 60);
        ctx.off_task(
            client,
            move || {
                let exe = util::exe().map_err(|e| e.to_string())?;
                let out = Process::new(exe)
                    .args(&args)
                    .stdin(Stdio::null())
                    .output()
                    .map_err(|e| e.to_string())?;
                let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&out.stderr));
                Ok::<String, String>(text)
            },
            move |server, client, done| {
                server.close_overlays(client, "message");
                let text = done.unwrap_or_else(|why| format!("Couldn't run the setup: {why}"));
                let mut lines = vec![vec![(String::new(), Tone::Plain)]];
                lines.extend(
                    text.trim_end()
                        .lines()
                        .map(|l| vec![(format!(" {l}"), Tone::Plain)]),
                );
                server.open(client, Box::new(TextBox::new(title, lines)), None);
            },
        );
    }

    /// "Run a part of Switchboard's setup": the parts `--parts` lists, then
    /// whether to run it or only check it.
    fn setup_part(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let mut rows = vec![PickItem::new("Every part", "")];
        rows.extend(crate::setup::PARTS.iter().map(|p| PickItem {
            text: p.name.to_string(),
            tags: p.about.to_string(),
            value: p.name.to_string(),
            ..PickItem::default()
        }));
        // Tab marks several, as repo-update.sh's fzf --multi did.
        let picker = Picker::new("A part of Switchboard's setup", rows)
            .named("setup-part")
            .prompt("part> ")
            .multi();
        ctx.pick_many(client, picker, |server, client, picked| {
            if picked.is_empty() {
                return;
            }
            let every = picked.iter().any(|p| p.value.is_empty());
            let parts: Vec<String> = if every {
                crate::setup::PARTS
                    .iter()
                    .map(|p| p.name.to_string())
                    .collect()
            } else {
                picked.iter().map(|p| p.value.clone()).collect()
            };
            let named = if every {
                "every part".to_string()
            } else {
                parts.join(", ")
            };
            let menu = Menu::new(
                format!("Switchboard setup: {named}"),
                vec![
                    MenuOption::new("Run it"),
                    MenuOption::new("Only check what it would change"),
                ],
            );
            server.choose(client, menu, move |server, client, chose| {
                let Some(chose) = chose else {
                    return;
                };
                let mut args = vec!["setup".to_string()];
                if chose == 1 {
                    args.push("--check".into());
                }
                args.extend(parts);
                let title = if chose == 1 {
                    format!("Switchboard setup: {named}, checked")
                } else {
                    format!("Switchboard setup: {named}")
                };
                server.with(|p: &mut crate::extras::Extras, ctx| {
                    p.run_setup(ctx, client, &title, args)
                });
            });
        });
    }

    // ── A PR or a ticket by number ──────────────────────────────────────────

    /// "Open a PR in the browser by number or URL" (pr-open.zsh): typed,
    /// the clipboard's when it holds one; empty is this tab's PR, as M-r
    /// opens it. A number is a PR of the pane's repository as `wtpr` takes
    /// a bare number (`worktree_from_pr::numbered_repo`, worked out off the
    /// server's task): `gh repo set-default`'s, else in a fork's clone the
    /// project its `upstream` remote names, else origin's. Then the browser,
    /// or a new tab working on it (`wtpr`).
    fn open_pr_number(&mut self, ctx: &mut dyn Ctx, client: ClientId, pane: Option<PaneId>) {
        let dir = Self::dir_or_home(ctx, pane);
        ctx.off_task(
            client,
            || {
                let clipboard = platform::paste();
                super::prefill(clipboard.as_deref(), |l| super::pr_typed(l).is_some())
            },
            move |server, client, prefill| {
                let ask = Ask::new(
                    "Open a PR",
                    "A PR number or URL; empty for this tab's PR, as M-r opens it.",
                )
                .text(prefill)
                .empty_ok();
                server.open(
                    client,
                    Box::new(ask),
                    Some(Box::new(move |server: &mut dyn Ctx, client, outcome| {
                        let Outcome::Picked(p) = outcome else {
                            return;
                        };
                        server.with(|this: &mut crate::extras::Extras, ctx| {
                            this.pr_typed_in(ctx, client, &p.value, dir)
                        });
                    })),
                );
            },
        );
    }

    fn pr_typed_in(&mut self, ctx: &mut dyn Ctx, client: ClientId, typed: &str, dir: PathBuf) {
        if typed.trim().is_empty() {
            ctx.with(|p: &mut crate::views::Views, ctx| {
                p.command(ctx, client, crate::views::Command::OpenPr)
            });
            return;
        }
        match super::pr_typed(typed) {
            Some(PrTyped::Url { url, number }) => self.pr_menu(ctx, client, url, number, dir),
            Some(PrTyped::Number(number)) => {
                let root = dir.clone();
                ctx.off_task(
                    client,
                    move || crate::cmd::worktree_from_pr::numbered_repo(&root),
                    move |server, client, repo| match repo {
                        Ok(repo) => {
                            let url = format!("https://github.com/{repo}/pull/{number}");
                            server.with(|p: &mut crate::extras::Extras, ctx| {
                                p.pr_menu(ctx, client, url, number, dir)
                            });
                        }
                        Err(why) => server.say(
                            Some(client),
                            &format!(
                                "PR {number} in {}: {why}. Paste the PR's URL instead.",
                                paths::tilde(&dir)
                            ),
                        ),
                    },
                );
            }
            None => ctx.say(
                Some(client),
                &format!("Not a PR number or GitHub PR URL: {}", typed.trim()),
            ),
        }
    }

    fn pr_menu(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        url: String,
        number: u64,
        dir: PathBuf,
    ) {
        let menu = Menu::new(
            format!("PR #{number}"),
            vec![
                MenuOption::new("Open it in the browser"),
                MenuOption::new("Work on it in a new tab (wtpr)"),
            ],
        );
        ctx.choose(client, menu, move |server, client, chose| match chose {
            Some(0) => {
                server.with(|p: &mut crate::views::Views, ctx| p.open_link(ctx, client, url))
            }
            Some(_) => {
                let work = crate::work::tab::Work::Pr { url, prompt: None };
                if let Some(tab) =
                    server.open_work_tab(client, &dir, work, crate::mux::server::Opened::Front)
                {
                    server.front(client, &[tab]);
                }
            }
            None => {}
        });
    }

    /// "Open a Linear ticket in the browser by ID, number or URL"
    /// (ticket-open.zsh): typed, the clipboard's when it holds one; empty is
    /// the Linear ticket the branch names, else the tab's (`ticket_here`), and a bare number takes the
    /// team key of the ticket the branch names. Then the browser, or a new
    /// tab working on it (`wt`) in the pane's repository.
    fn open_ticket_id_typed(&mut self, ctx: &mut dyn Ctx, client: ClientId, pane: Option<PaneId>) {
        let dir = Self::dir_or_home(ctx, pane);
        // The tab's ticket from the directory its work is in (a review
        // tab's checkout, `@tab_dir`), the pane's own kept for starting work.
        let branch_ticket = pane.and_then(|p| {
            let tab = ctx.pane(p)?.tab;
            let here = ctx.pane_dir(p).unwrap_or_else(|| dir.clone());
            // Notes beside the work reads the work's, as M-i does.
            let work_dir = crate::views::Views::work_dir(ctx, tab, p, here);
            ctx.part::<crate::views::Views>()
                .ticket_here(ctx, tab, &work_dir)
        });
        let known = branch_ticket.clone();
        ctx.off_task(
            client,
            move || {
                let clipboard = platform::paste();
                super::prefill(clipboard.as_deref(), |l| {
                    !l.chars().all(|c| c.is_ascii_digit() || c == '#')
                        && super::ticket_typed(l, known.as_deref()).is_ok()
                })
            },
            move |server, client, prefill| {
                let ask = Ask::new(
                    "Open a ticket",
                    "A ticket ID, number or Linear URL; empty for the Linear ticket the branch names, else the tab's.",
                ).text(prefill).empty_ok();
                server.open(
                    client,
                    Box::new(ask),
                    Some(Box::new(move |server: &mut dyn Ctx, client, outcome| {
                        let Outcome::Picked(p) = outcome else {
                            return;
                        };
                        server.with(|this: &mut crate::extras::Extras, ctx| this.ticket_typed_in(ctx, client, &p.value, dir, branch_ticket));
                    })),
                );
            },
        );
    }

    fn ticket_typed_in(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        typed: &str,
        dir: PathBuf,
        branch_ticket: Option<String>,
    ) {
        // Empty is the branch's Linear ticket, this command being Linear's.
        if typed.trim().is_empty() {
            // Linear turned off while the box was open opens nothing.
            if !settings::is_on(settings::Key::LINEAR) {
                ctx.with(|p: &mut crate::views::Views, ctx| p.service_off(ctx, client, "linear"));
                return;
            }
            match branch_ticket {
                Some(id) => {
                    ctx.with(|p: &mut crate::views::Views, ctx| p.open_ticket_id(ctx, client, id))
                }
                None => ctx.say(Some(client), "No Linear ticket in this branch or tab name"),
            }
            return;
        }
        let (id, url) = match super::ticket_typed(typed, branch_ticket.as_deref()) {
            Ok(TicketTyped::Url { url, id }) => (id, Some(url)),
            Ok(TicketTyped::Id(id)) => (id, None),
            Err(why) => {
                ctx.say(Some(client), &why);
                return;
            }
        };
        let menu = Menu::new(
            id.clone(),
            vec![
                MenuOption::new("Open it in the browser"),
                MenuOption::new("Work on it in a new tab (wt)"),
            ],
        );
        ctx.choose(client, menu, move |server, client, chose| match chose {
            Some(0) => match url {
                Some(url) => {
                    server.with(|p: &mut crate::views::Views, ctx| p.open_link(ctx, client, url))
                }
                None => server
                    .with(|p: &mut crate::views::Views, ctx| p.open_ticket_id(ctx, client, id)),
            },
            Some(_) => {
                let Some(repo) = crate::work::serve::main_clone(&dir) else {
                    server.say(
                        Some(client),
                        &format!(
                            "{} isn't in a repository, so there is nowhere to work on {id}.",
                            paths::tilde(&dir)
                        ),
                    );
                    return;
                };
                let work = crate::work::tab::Work::Ticket(id);
                if let Some(tab) =
                    server.open_work_tab(client, &repo, work, crate::mux::server::Opened::Front)
                {
                    server.front(client, &[tab]);
                }
            }
            None => {}
        });
    }
}

/// `C-w`, as a key.
fn ctrl_w() -> Key {
    Key::new(KeyCode::Char('w'), Mods::CTRL)
}

fn is_pane_nav(key: &Key) -> bool {
    *key == ctrl_w()
}
