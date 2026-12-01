//! What changing a row of mission control's Settings view does: a
//! setting flipped, set to a choice or typed in, a setting kept in a file
//! of your own changed or the file opened in your editor, a repository's
//! way of landing chosen and saved in repos.json, and the rows of your own
//! files read for the view (`settings_view`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::Mission;
use super::ask::Ask;
use super::choices::{self, Choice, Do};
use crate::items::Item;
use crate::mux::server::{ClientId, Server};
use crate::ui::{Menu, MenuOption, Outcome};
use crate::{settings, util};

/// How long your own files' Settings rows are kept before they are read
/// again.
pub(crate) const OWN_EVERY: Duration = Duration::from_secs(3);
/// How long before a repository's landing is worked out again after a look
/// that failed.
const LANDING_RETRY: Duration = Duration::from_secs(5 * 60);

/// The file the Settings view opens for the chosen row: a file of yours
/// for one of its settings (`repos.json` for a repository's landing), else
/// the settings file, with the folder it is in.
pub(crate) fn settings_file_of(item: Option<&Item>) -> (PathBuf, String) {
    if let Some(file) = super::settings_view::file_of(item) {
        return (crate::usage::own::dir_of(&file), file);
    }
    // A relative SWITCHBOARD_SETTINGS is the server's, not the editor's,
    // which starts in the file's folder. A setting of this computer's own
    // is in this computer's file, never the synced one.
    let computer = item.is_some_and(|i| {
        i.id == format!("header:{}", settings::THIS_COMPUTER)
            || i.data
                .get("setting")
                .and_then(serde_json::Value::as_str)
                .and_then(settings::Key::named)
                .is_some_and(settings::is_computer)
    });
    let path = if computer {
        settings::local_settings_file()
    } else {
        settings::settings_file()
    };
    let path = std::path::absolute(&path).unwrap_or(path);
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let file = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings.json".into());
    (dir, file)
}

impl Server {
    /// Your own files' Settings rows, each repository's landing first (from
    /// repos.json), read again at most every `OWN_EVERY`.
    pub(crate) fn mission_own(&mut self) -> Vec<Item> {
        if let Some((at, items)) = &self.mission.own
            && at.elapsed() < OWN_EVERY
        {
            return items.clone();
        }
        let repos = self
            .tab_repos()
            .into_iter()
            .map(|(r, _)| r)
            .collect::<Vec<_>>();
        let mut items = crate::usage::own::landing_items(&repos);
        items.extend(crate::usage::own::own_items(&crate::usage::own::own_dir()));
        self.mission.own = Some((Instant::now(), items.clone()));
        items
    }

    /// A Settings row changed, as its menu's first choice: an on/off
    /// flipped or a choice to the next, a setting kept in a file of yours,
    /// or a repository's landing.
    pub(crate) fn change_item(&mut self, client: ClientId, m: &mut Mission, item: &Item) {
        if let Some(key) = item.data.get("setting").and_then(Value::as_str) {
            let key = key.to_string();
            if let Some(note) = self.change_setting(&key) {
                m.note = Some(note);
            }
        } else if item.data.get("own").is_some() {
            self.change_own(client, m, item);
        } else if item.data.get("repo_setting").is_some() {
            self.change_repo(client, m, item);
        }
    }

    /// A Settings row's menu: changing it, then its file in your editor.
    pub(crate) fn setting_choices(item: &Item) -> Vec<Choice> {
        let mut out = Vec::new();
        let change = |label: String| Choice {
            key: 'c',
            label,
            act: Do::Change(Box::new(item.clone())),
        };
        if let Some(key) = item.data.get("setting").and_then(Value::as_str) {
            let option = settings::read_settings().into_iter().find(|o| o.key == key);
            match option {
                Some(o) if o.choices.is_none() && o.is_on() => {
                    out.push(change("Turn it off".into()))
                }
                Some(o) if o.choices.is_none() => out.push(change("Turn it on".into())),
                Some(o) => out.extend(choices::every_choice(&o)),
                None => out.push(change("Change it".into())),
            }
        } else if item.data.get("own").is_some() || item.data.get("repo_setting").is_some() {
            out.push(change("Change it".into()));
        }
        let (dir, file) = settings_file_of(Some(item));
        out.push(Choice {
            key: 'e',
            label: format!("Open {file} in your editor"),
            act: Do::EditFile { dir, file },
        });
        out
    }

    /// A setting to its next value, written to the settings file and taken
    /// up at once; what went wrong, if anything.
    fn change_setting(&mut self, key: &str) -> Option<String> {
        let option = settings::read_settings()
            .into_iter()
            .find(|o| o.key == key)?;
        self.set_setting(key, option.next_value())
    }

    /// A setting set to one of its choices from its menu, or a number typed
    /// in, and Settings drawn again; what went wrong said.
    pub(crate) fn set_setting_shown(&mut self, client: ClientId, key: &str, value: Value) {
        if let Some(note) = self.set_setting(key, value) {
            self.mission_note(client, note);
        }
        self.mission_prepare(client);
        self.mission_redraw();
    }

    /// A setting's number or folder typed in, starting from the one it
    /// has, for an option that takes one besides its choices
    /// (`settings::Typed`).
    pub(crate) fn type_setting(&mut self, client: ClientId, key: String) {
        use settings::TypedKind;
        let Some(option) = settings::read_settings().into_iter().find(|o| o.key == key) else {
            return;
        };
        let Some(typed) = option.typed.clone() else {
            return;
        };
        let (title, hint, now) = match typed.kind {
            TypedKind::Number => (
                format!("{} ({})", option.label, typed.unit),
                format!("A number from {}.", typed.least),
                typed.number(&option.value).map(|n| n.to_string()),
            ),
            TypedKind::Folder => (
                option.label.clone(),
                "A folder, as ~/... or an absolute path.".to_string(),
                typed.words(&option.value),
            ),
            TypedKind::Text => (
                option.label.clone(),
                "Words on one line.".to_string(),
                typed.words(&option.value),
            ),
        };
        let ask = Ask::new(title, hint).text(now.unwrap_or_default());
        self.open(
            client,
            Box::new(ask),
            Some(Box::new(move |server: &mut Server, client, outcome| {
                let Outcome::Picked(p) = outcome else {
                    return;
                };
                let given = p.value.trim();
                let value = Value::from(given);
                let refused = match typed.kind {
                    TypedKind::Number => typed
                        .number(&value)
                        .is_none()
                        .then(|| format!("Not saved: {given} isn't a number from {}", typed.least)),
                    TypedKind::Folder => (!typed.folder(&value).is_some_and(|d| d.is_dir()))
                        .then(|| format!("Not saved: {given} isn't a folder")),
                    TypedKind::Text => typed
                        .text(&value)
                        .is_none()
                        .then(|| "Not saved: it is empty".to_string()),
                };
                if let Some(refused) = refused {
                    server.mission_note(client, refused);
                    return;
                }
                server.set_setting_shown(client, &key, value);
            })),
        );
    }

    /// A setting set to `value`, written to the settings file and taken up
    /// at once; what went wrong, if anything.
    fn set_setting(&mut self, key: &str, value: Value) -> Option<String> {
        if let Err(e) = settings::Key::named(key)
            .ok_or_else(|| anyhow::anyhow!("no setting named {key}"))
            .and_then(|key| settings::write_setting(key, value))
        {
            return Some(format!("Couldn't save it: {e}"));
        }
        settings::reload_settings();
        self.fit_sidebars();
        for c in self.clients.values_mut() {
            c.dirty = true;
        }
        None
    }

    /// A file of yours (or the settings file) opened in your editor in a
    /// tab of its own, mission control closed.
    pub(crate) fn edit_own_file(&mut self, client: ClientId, dir: &Path, file: &str) {
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join(file);
        let editor = std::env::var("VISUAL")
            .ok()
            .filter(|e| !e.trim().is_empty())
            .or_else(|| {
                std::env::var("EDITOR")
                    .ok()
                    .filter(|e| !e.trim().is_empty())
            })
            .unwrap_or_else(|| "vi".into());
        let mut command: Vec<String> = editor.split_whitespace().map(str::to_string).collect();
        command.push(path.to_string_lossy().into_owned());
        self.mission_close(client);
        self.mission_new_tab(client, dir, Some(command), Some(file.to_string()));
    }

    /// Enter on a setting kept in a file of yours: typed in, starting from
    /// what it is; a Chrome profile picked from Chrome's own; a whole file
    /// opened in your editor in a tab of its own.
    fn change_own(&mut self, client: ClientId, m: &mut Mission, item: &Item) {
        use crate::usage::own;
        let o = &item.data["own"];
        let text = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let (file, key, label, typed) = (text("file"), text("key"), text("label"), text("typed"));
        let min = o.get("min").and_then(Value::as_i64).unwrap_or(0);
        let kind = match text("kind").as_str() {
            "number" => own::Kind::Number,
            "list" => own::Kind::List,
            "map" => own::Kind::Map,
            "profile" => own::Kind::Profile,
            "file" => own::Kind::File,
            "rules" => own::Kind::Rules,
            #[cfg(feature = "phone")]
            "phones" => own::Kind::Phones,
            _ => own::Kind::Text,
        };
        let dir = own::dir_of(&file);
        match kind {
            own::Kind::Rules => self.change_rules(client, dir),
            #[cfg(feature = "phone")]
            own::Kind::Phones => {
                let devices: Vec<String> = crate::phone::pairing::devices()
                    .into_iter()
                    .map(|d| d.device)
                    .collect();
                if devices.is_empty() {
                    m.note = Some("No phone is paired.".into());
                    return;
                }
                let options = devices
                    .iter()
                    .map(|d| MenuOption::new(format!("Unpair {d}")))
                    .collect();
                self.choose(
                    client,
                    Menu::new(label, options),
                    move |server, client, chose| {
                        let Some(device) = chose.and_then(|i| devices.get(i)) else {
                            return;
                        };
                        let said = match crate::phone::pairing::revoke(device) {
                            Ok(true) => format!("{device} is no longer paired."),
                            Ok(false) => format!("{device} wasn't paired."),
                            Err(e) => format!("Couldn't unpair {device}: {e}"),
                        };
                        server.mission.own = None;
                        server.mission_note(client, said);
                    },
                );
            }
            own::Kind::Profile => {
                let Some(profiles) = own::chrome_profiles() else {
                    m.note = Some(
                        "Chrome has no profiles here: it isn't installed, or hasn't been opened yet."
                            .into(),
                    );
                    return;
                };
                let mut labels: Vec<String> = profiles
                    .iter()
                    .map(|p| {
                        if p.name == p.dir {
                            p.name.clone()
                        } else {
                            format!("{} ({})", p.name, p.dir)
                        }
                    })
                    .collect();
                labels.push("None (the default browser)".into());
                let mut dirs: Vec<String> = profiles.iter().map(|p| p.dir.clone()).collect();
                dirs.push(String::new());
                let at = profiles
                    .iter()
                    .position(|p| p.dir == typed)
                    .unwrap_or(profiles.len());
                let menu =
                    Menu::new(label.clone(), labels.iter().map(MenuOption::new).collect()).at(at);
                self.choose(client, menu, move |server, client, chose| {
                    let Some(value) = chose.and_then(|i| dirs.get(i)) else {
                        return;
                    };
                    let said = match own::write_own(&dir, &file, &key, kind, value, min) {
                        Ok(()) => format!("Saved {label} in {}", crate::files::shown(&file)),
                        Err(e) => format!("Not saved: {e}"),
                    };
                    server.mission.own = None;
                    server.mission_note(client, said);
                });
            }
            own::Kind::File => self.edit_own_file(client, &dir, &file),
            _ => {
                let hint = match kind {
                    own::Kind::Number => "A number; empty for the default.",
                    own::Kind::List => "Comma-separated; empty to unset it.",
                    own::Kind::Map => "site=profile, comma-separated; empty to unset it.",
                    _ => "Empty to unset it.",
                };
                let ask = Ask::new(format!("{label} ({file})"), hint)
                    .text(typed)
                    .empty_ok();
                self.open(
                    client,
                    Box::new(ask),
                    Some(Box::new(move |server: &mut Server, client, outcome| {
                        let Outcome::Picked(p) = outcome else {
                            return;
                        };
                        let saved = own::write_own(&dir, &file, &key, kind, &p.value, min);
                        let said = match &saved {
                            Ok(()) => format!("Saved {label} in {}", crate::files::shown(&file)),
                            Err(e) => format!("Not saved: {e}"),
                        };
                        if file == "sidebar.json" {
                            server.sidebar_load();
                        }
                        server.mission.own = None;
                        // Which file of your rules' repository is read:
                        // ~/.claude/CLAUDE.md is written again to import it.
                        if file == "claude.json" && saved.is_ok() {
                            server.claude_md_setup(client, said);
                        } else {
                            server.mission_note(client, said);
                        }
                    })),
                );
            }
        }
    }

    /// Enter on a repository's row in Settings' Repositories: the way its
    /// work lands from the menu of ways (`choose_way`), where its work is
    /// kept, its review and where its tests run from a menu each, squash on or off, and a command typed in, written to
    /// ~/.config/switchboard/repos.json (`repos::set_repo`), as the daemon's
    /// `changeRepo` did.
    fn change_repo(&mut self, client: ClientId, m: &mut Mission, item: &Item) {
        let r = &item.data["repo_setting"];
        let repo = r["repo"].as_str().unwrap_or("").to_string();
        let field = r["field"].as_str().unwrap_or("").to_string();
        let now = r["value"].clone();
        let save = move |server: &mut Server, client: ClientId, value: Value| {
            let ask_first = server
                .part::<crate::autopilot::Autopilot>()
                .would_close_unasked(&repo, &field, &value);
            let write = move |server: &mut Server, client: ClientId| {
                let said = match crate::repos::set_repo(&repo, &field, value) {
                    Ok(()) => format!(
                        "Saved {repo}'s {field} in {}",
                        crate::files::shown("repos.json")
                    ),
                    Err(e) => format!("Not saved: {e}"),
                };
                server.mission.own = None;
                server.mission_note(client, said);
            };
            // Autopilot landing there without asking would start taking
            // its issues, closing each it lands unasked: asked first, as
            // starting it on them is.
            if ask_first {
                let (question, list) = crate::autopilot::line::issues_question();
                server.ask(
                    client,
                    crate::ui::Confirm::new(question).list(list),
                    move |server, client, yes| {
                        if yes {
                            write(server, client);
                        } else {
                            server.mission.own = None;
                            server.mission_note(client, "Not saved".to_string());
                        }
                    },
                );
            } else {
                write(server, client);
            }
        };
        let name = r["repo"].as_str().unwrap_or("").to_string();
        match r["field"].as_str().unwrap_or("") {
            "lands" => self.choose_way(
                client,
                name,
                now.as_str().and_then(crate::repos::Way::parse),
            ),
            field @ ("tickets" | "review" | "testIn") => {
                let options: Vec<(&str, &str)> = match field {
                    "tickets" => std::iter::once((
                        "unset",
                        "Not set: /shape, wt <number>, M-i and autopilot refuse",
                    ))
                    .chain(crate::tickets::Kept::all().map(|k| (k.key(), k.label())))
                    .collect(),
                    "testIn" => vec![
                        ("here", "Here, in the worktree"),
                        ("ci", "In CI, on a ci/ branch of the landing's own"),
                    ],
                    _ => crate::repos::REVIEWS.iter().map(|r| (*r, *r)).collect(),
                };
                let at = options
                    .iter()
                    .position(|(v, _)| now.as_str() == Some(v))
                    .unwrap_or(0);
                let values: Vec<String> = options.iter().map(|(v, _)| v.to_string()).collect();
                let title = if field == "tickets" {
                    format!("{name}: where its work is kept")
                } else if field == "testIn" {
                    format!("{name}: where the tests run")
                } else {
                    format!("{name}: the review before the push")
                };
                let menu = Menu::new(
                    title,
                    options.iter().map(|(_, l)| MenuOption::new(*l)).collect(),
                )
                .at(at);
                self.choose(client, menu, move |server, client, chose| {
                    if let Some(v) = chose.and_then(|i| values.get(i)) {
                        save(server, client, Value::String(v.clone()));
                    }
                });
            }
            "squash" => {
                let on = now.as_bool().unwrap_or(true);
                let said = match crate::repos::set_repo(&name, "squash", Value::Bool(!on)) {
                    Ok(()) => format!(
                        "Saved {name}'s squash in {}",
                        crate::files::shown("repos.json")
                    ),
                    Err(e) => format!("Not saved: {e}"),
                };
                self.mission.own = None;
                m.note = Some(said);
            }
            field => {
                let title = match field {
                    "issueLabel" => format!("{name}: the label autopilot takes issues by"),
                    "serviceLabel" => format!("{name}: the label the service merges by"),
                    "serviceComment" => {
                        format!("{name}: the comment that hands a PR to the service")
                    }
                    "serviceCheck" => format!("{name}: the check the service reports"),
                    "test" => format!("{name}: the tests"),
                    "afterRebase" => format!("{name}: the check after a clean rebase"),
                    _ => format!("{name}: the command before the push"),
                };
                let about = if field == "issueLabel" {
                    "One GitHub label, with no quotes; empty for none, so autopilot takes no issues."
                } else if field == "serviceLabel" {
                    "The one GitHub label the service merges a PR by; empty for none."
                } else if field == "serviceComment" {
                    "One comment, such as a bot's /merge, posted on a PR to hand it to the service; empty for none."
                } else if field == "serviceCheck" {
                    "The name of the check the service reports on a PR; empty for none."
                } else {
                    "A shell command run in the worktree; empty for none."
                };
                let ask = Ask::new(title, about)
                    .text(now.as_str().unwrap_or("").to_string())
                    .empty_ok();
                self.open(
                    client,
                    Box::new(ask),
                    Some(Box::new(move |server: &mut Server, client, outcome| {
                        if let Outcome::Picked(p) = outcome {
                            save(server, client, Value::String(p.value.trim().to_string()));
                        }
                    })),
                );
            }
        }
    }

    /// Enter on a repository's row in Settings' Repositories: the menu of
    /// the five ways its work can land (board 192), the one set marked,
    /// each with what a tab does, when it is done, what it fixes, what it
    /// never does and what it needs, with whether that is set up here; and
    /// under them, that a change applies from the next landing, the tabs
    /// landing now finishing the way they started with. A merge service
    /// asks for its label and check before it is saved.
    fn choose_way(&mut self, client: ClientId, repo: String, set: Option<crate::repos::Way>) {
        use crate::repos::Way;
        let setup = crate::repos::setup_in(&crate::repos::setup_file(), &repo);
        let entry = crate::repos::entry_of(&crate::repos::read_safely(), &repo);
        let options: Vec<MenuOption> = Way::ALL
            .iter()
            .map(|&way| {
                let check = crate::repos::check(way, setup.as_ref(), &entry);
                let mark = match check.ok {
                    Some(true) => "✓",
                    Some(false) => "✗",
                    None => "?",
                };
                let rows = way
                    .facts()
                    .into_iter()
                    .map(|(label, words)| {
                        let words = if label == "it needs" {
                            format!("{words}: {mark} {}", check.words)
                        } else {
                            words.to_string()
                        };
                        (label.to_string(), words)
                    })
                    .collect();
                let dot = if Some(way) == set { "●" } else { "○" };
                let ellipsis = if way == Way::Service { "…" } else { "" };
                MenuOption::new(format!("{dot} {}{ellipsis}", way.label()))
                    .aside(way.aside())
                    .about(way.label(), rows)
            })
            .collect();
        let landing_now = self
            .sources
            .landing
            .repos
            .iter()
            .filter(|r| {
                r.repo
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&repo))
            })
            .map(|r| usize::from(r.holder.is_some()) + r.waiting.len() + r.prs.prs.len())
            .sum::<usize>();
        let foot = match (set, landing_now) {
            (Some(way), n) if n > 0 => format!(
                "{n} {} landing by {} and {} that way; a change applies from the next landing.",
                if n == 1 { "tab is" } else { "tabs are" },
                way.label(),
                if n == 1 { "finishes" } else { "finish" }
            ),
            _ => "A change applies from the next landing; a branch landing already finishes the way it started with.".to_string(),
        };
        let at = set
            .and_then(|s| Way::ALL.iter().position(|w| *w == s))
            .unwrap_or(0);
        let menu = Menu::new(format!("How {repo} lands"), options)
            .foot("Changing it", foot)
            .at(at);
        let label_now = crate::repos::service_of(&entry);
        self.choose(client, menu, move |server, client, chose| {
            let Some(&way) = chose.and_then(|i| Way::ALL.get(i)) else {
                return;
            };
            if way != Way::Service {
                server.save_way(client, &repo, way, None);
                return;
            }
            let (label, comment, check) = label_now
                .map(|s| {
                    (
                        s.label.unwrap_or_default(),
                        s.comment.unwrap_or_default(),
                        s.check,
                    )
                })
                .unwrap_or_default();
            let ask = Ask::new(
                format!("{repo}: the label the service merges by"),
                "The one GitHub label queue-and-clean adds once a PR's checks pass, for the service to merge it; empty for none, when a comment hands it over.",
            )
            .text(label)
            .empty_ok();
            server.open(
                client,
                Box::new(ask),
                Some(Box::new(move |server: &mut Server, client, outcome| {
                    let Outcome::Picked(p) = outcome else {
                        return;
                    };
                    let label = p.value.trim().to_string();
                    let ask = Ask::new(
                        format!("{repo}: the comment that hands a PR to the service"),
                        "The comment queue-and-clean posts once a PR's checks pass, such as a bot's /merge; empty for none, when the label hands it over.",
                    )
                    .text(comment)
                    .empty_ok();
                    server.open(
                        client,
                        Box::new(ask),
                        Some(Box::new(move |server: &mut Server, client, outcome| {
                            let Outcome::Picked(p) = outcome else {
                                return;
                            };
                            let comment = p.value.trim().to_string();
                            if label.is_empty() && comment.is_empty() {
                                server.mission.own = None;
                                server.mission_note(
                                    client,
                                    "Not saved: a merge service needs the label or the comment that hands it a PR",
                                );
                                return;
                            }
                            let ask = Ask::new(
                                format!("{repo}: the check the service reports"),
                                "The name of the check the service reports on a PR, which queue-and-clean waits on.",
                            )
                            .text(check);
                            server.open(
                                client,
                                Box::new(ask),
                                Some(Box::new(move |server: &mut Server, client, outcome| {
                                    if let Outcome::Picked(p) = outcome {
                                        let check = p.value.trim().to_string();
                                        server.save_way(
                                            client,
                                            &repo,
                                            Way::Service,
                                            Some([label, comment, check]),
                                        );
                                    }
                                })),
                            );
                        })),
                    );
                })),
            );
        });
    }

    /// Saves a repository's way in repos.json, a merge service's label,
    /// comment and check first, and says so.
    fn save_way(
        &mut self,
        client: ClientId,
        repo: &str,
        way: crate::repos::Way,
        service: Option<[String; 3]>,
    ) {
        let saved = service
            .map(|values| {
                let mut keys: Vec<(&str, String)> =
                    ["serviceLabel", "serviceComment", "serviceCheck"]
                        .into_iter()
                        .zip(values)
                        .collect();
                // What is set goes first, so taking the other hand-over out
                // never leaves the service with none in between.
                keys.sort_by_key(|(_, v)| v.is_empty());
                keys.into_iter().try_for_each(|(key, value)| {
                    crate::repos::set_repo(repo, key, Value::String(value))
                })
            })
            .unwrap_or(Ok(()))
            .and_then(|()| crate::repos::set_repo(repo, "lands", Value::String(way.key().into())));
        let said = match saved {
            Ok(()) => format!("{repo} lands by {} from its next landing", way.label()),
            Err(e) => format!("Not saved: {e}"),
        };
        self.mission.own = None;
        self.mission_note(client, said);
    }

    /// Each GitHub repository the tabs are in, once, with a directory of it.
    pub(crate) fn tab_repos(&mut self) -> Vec<(String, PathBuf)> {
        let mut out: Vec<(String, PathBuf)> = Vec::new();
        for tab in self.source_tabs() {
            if let (Some(repo), Some(path)) = (tab.repo, tab.path)
                && !out
                    .iter()
                    .any(|(r, _)| r.eq_ignore_ascii_case(&repo.to_string()))
            {
                out.push((repo.to_string(), path));
            }
        }
        out
    }

    /// Going to Settings asks GitHub, in the background, whether each way
    /// to land is set up for each repository a tab is in and each
    /// repos.json names by `owner/name` (`repos::ask_setup`), for its
    /// Repositories row's ✓ or ✗, kept in the state directory; only with the
    /// github setting on, each at most once a day and every `LANDING_RETRY`.
    pub(crate) fn work_out_landing(&mut self) {
        if !settings::is_on(settings::Key::GITHUB) || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        let file = crate::repos::setup_file();
        let now = util::now_ms();
        let mut repos: Vec<String> = self.tab_repos().into_iter().map(|(r, _)| r).collect();
        let data = crate::repos::read_safely();
        for key in data.keys() {
            if crate::integrations::github::parse_name_with_owner(key).is_some()
                && !repos.iter().any(|r| r.eq_ignore_ascii_case(key))
            {
                repos.push(key.clone());
            }
        }
        let mut due = Vec::new();
        for repo in repos {
            // A merge service's check needs its names, which an answer kept
            // by an earlier build, or a look for them that failed, lacks.
            let entry = crate::repos::landing_entry(&data, &repo);
            let service = (crate::repos::lands_of(&entry) == Some(crate::repos::Way::Service))
                .then(|| crate::repos::service_of(&entry))
                .flatten();
            let fresh = crate::repos::setup_in(&file, &repo).is_some_and(|s| {
                now - s.at < crate::repos::DAY_MS && service.as_ref().is_none_or(|v| s.knows(v))
            });
            let asked = self
                .mission
                .landing_asked
                .get(&repo)
                .is_some_and(|at| at.elapsed() < LANDING_RETRY);
            if fresh || asked {
                continue;
            }
            self.mission
                .landing_asked
                .insert(repo.clone(), Instant::now());
            due.push(repo);
        }
        if due.is_empty() {
            return;
        }
        // One at a time, since each answer is read into the file and
        // written back whole.
        tokio::task::spawn_blocking(move || {
            for repo in due {
                match crate::repos::ask_setup(&repo, now) {
                    Ok(setup) => crate::repos::remember_setup(&file, &repo, &setup),
                    Err(e) => eprintln!("settings: how {repo} can land: {e}"),
                }
            }
        });
    }

    /// Settings' "Your CLAUDE.md": where your rules come from, the local
    /// file, another file or a git repository, the last two typed in;
    /// written to claude.json, then setup's claude-md part run (the daemon's
    /// `claudeMdChoices` and `setClaudeMd`).
    fn change_rules(&mut self, client: ClientId, dir: PathBuf) {
        let menu = Menu::new(
            "Where your CLAUDE.md's rules come from",
            vec![
                MenuOption::new(format!("Local file, {}", crate::files::shown("CLAUDE.md"))),
                MenuOption::new("Another file…"),
                MenuOption::new("A git repository…"),
            ],
        );
        self.choose(client, menu, move |server, client, chose| {
            let (title, hint, repo) = match chose {
                Some(0) => {
                    server.save_rules(client, &dir, None, None);
                    return;
                }
                Some(1) => (
                    "Your CLAUDE.md: a file",
                    "The path of the file that holds your rules (~ for your home).",
                    false,
                ),
                Some(2) => (
                    "Your CLAUDE.md: a repository",
                    "Its URL, as git clone takes it. Your rules are its CLAUDE.md, at its root or in a folder; it is cloned into ~/.local/share/switchboard/claude-md and pulled each time setup runs.",
                    true,
                ),
                _ => return,
            };
            let ask = Ask::new(title, hint);
            server.open(
                client,
                Box::new(ask),
                Some(Box::new(move |server: &mut Server, client, outcome| {
                    let Outcome::Picked(p) = outcome else {
                        return;
                    };
                    let typed = p.value.trim().to_string();
                    if typed.is_empty() {
                        return;
                    }
                    if repo {
                        server.save_rules(client, &dir, Some(&typed), None);
                    } else {
                        server.save_rules(client, &dir, None, Some(&typed));
                    }
                })),
            );
        });
    }

    fn save_rules(&mut self, client: ClientId, dir: &Path, repo: Option<&str>, path: Option<&str>) {
        self.mission.own = None;
        match crate::usage::own::write_rules(dir, repo, path) {
            Ok(()) => {
                let (_, words) = crate::usage::own::rules_source(
                    dir,
                    &crate::usage::own::read_own(dir, "claude.json").unwrap_or_default(),
                );
                self.claude_md_setup(client, format!("Your CLAUDE.md: {words}"));
            }
            Err(e) => self.mission_note(client, format!("Not saved: {e}")),
        }
    }

    /// Setup's claude-md part, run after claude.json changed, which clones a
    /// repository named and writes ~/.claude/CLAUDE.md to import the rules;
    /// `said` is said with what it changed, or why it couldn't finish.
    fn claude_md_setup(&mut self, client: ClientId, said: String) {
        self.mission_busy(client, "Writing your CLAUDE.md", None, async move {
            let result = tokio::task::spawn_blocking(crate::setup::run_claude_md)
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            Some(match result {
                Ok(changed) if changed.is_empty() => said,
                Ok(changed) => format!("{said} ({changed})"),
                Err(why) => format!("{said}; setup couldn't finish: {why}"),
            })
        });
    }
}
