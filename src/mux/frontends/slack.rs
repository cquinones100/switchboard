//! The Slack view's rows, and the thread of one of them: a row says who
//! started its thread, who is in it and how much of it is new, and its
//! messages are asked for by themselves (`Wanted::SlackThread`), since every
//! row's would make the view too much to send at each change. A thread that
//! isn't kept is read as it is asked for, what has been read of it told
//! meanwhile, and its row's `thread_at` changes as each part of it comes.
//! People's photos and the pictures in a thread are asked for by an id of
//! their own each (`Wanted::Picture`). The phone is sent none of it.

use std::time::SystemTime;

use switchboard_protocol as wire;
use switchboard_protocol::action::{Done, Outcome};
use switchboard_protocol::server::Reply;
use switchboard_protocol::slack as is;

use super::limits::Audience;
use super::state::tab_id;
use crate::day::slack_emoji::{self, with_standard};
use crate::day::slack_thread::{self, SlackFile};
use crate::day::{Day, calendar_view, slack_view};
use crate::items::Item;
use crate::mission::slack_board::{self, Kind};
use crate::mission::slack_told::{self, Seen, Told};
use crate::mission::{board_view, history, views::View};

use crate::mux::server::Server;
use crate::photos::{Kept, Photos, Service, Store, Who};
use crate::remote::options::GONE;
use crate::settings::{self, Key};
use crate::util;

const FACE: &str = "slack-face:";
const FILE: &str = "slack-file:";

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A message's own time, from Slack's id of it.
fn millis(ts: &str) -> i64 {
    (ts.parse::<f64>().unwrap_or(0.0) * 1000.0) as i64
}

/// An emoji by its name: itself, or its code for the workspace's own.
fn emoji(name: &str) -> String {
    let code = format!(":{name}:");
    if slack_emoji::on() {
        with_standard(&code)
    } else {
        code
    }
}

fn kind_of(kind: Kind) -> is::SlackSectionKind {
    match kind {
        Kind::Mentions => is::SlackSectionKind::Mentions,
        Kind::Threads => is::SlackSectionKind::Threads,
        Kind::Reminders => is::SlackSectionKind::Reminders,
        Kind::Direct => is::SlackSectionKind::Direct,
        Kind::Channel => is::SlackSectionKind::Channel,
    }
}

fn reaction_of(item: &Item) -> Option<is::SlackReaction> {
    let words = |key: &str| item.data["reaction"][key].as_str().unwrap_or_default();
    let name = Some(words("name")).filter(|name| !name.is_empty())?;
    Some(is::SlackReaction {
        by: named(words("from")),
        emoji: emoji(name),
    })
}

pub(super) fn ticket_of(named: slack_told::NamedTicket) -> is::SlackTicket {
    is::SlackTicket {
        name: named.name,
        title: named.title,
        state: named.state,
        tab: named.tab.map(|tab| tab_id(tab.id)),
    }
}

fn named(name: &str) -> String {
    let known = Some(name).filter(|name| !name.is_empty());
    known.unwrap_or("Someone").to_string()
}

/// What reads a picture, its media type with it.
type Reads = Box<dyn FnOnce() -> Option<(String, Vec<u8>)> + Send>;

fn media_of(bytes: &[u8]) -> Option<String> {
    let format = image::guess_format(bytes).ok()?;
    Some(format.to_mime_type().to_string())
}

impl Server {
    /// Loads these people's photos, for a client that shows them.
    pub(in crate::mux) fn slack_faces(&mut self, people: &[Who]) {
        self.with(|p: &mut Photos, ctx| {
            let away = ctx.away();
            for who in people.iter().filter(|_| !away) {
                p.photo(ctx, who);
            }
        });
    }

    /// Someone, with their photo once it has loaded, which this doesn't set
    /// off: the views are sent whether or not Slack is looked at.
    fn slack_person(&self, user: &str, name: &str) -> is::SlackPerson {
        let who = (!user.is_empty()).then(|| Who::new(Service::Slack, user));
        let photo = who.filter(|who| self.part::<Photos>().has(who));
        is::SlackPerson {
            name: named(name),
            photo: photo.map(|_| wire::PictureId(format!("{FACE}{user}"))),
        }
    }

    /// Has each row of the Slack view say what it is there.
    pub(super) fn slack_rows(&self, view: &View, made: &mut switchboard_protocol::state::View) {
        let items = &view.data.items;
        let mut rows = std::collections::HashMap::new();
        for section in slack_board::sections(items) {
            let person = (section.kind == Kind::Direct)
                .then(|| self.slack_person(&section.user, &section.title));
            for at in section.items {
                let item = &items[at];
                let section = is::SlackSection {
                    id: slack_told::section_id(item),
                    kind: kind_of(section.kind),
                    title: section.title.clone(),
                    person: person.clone(),
                };
                rows.insert(history::own_id(item), self.slack_row(item, section));
            }
        }
        for item in made.groups.iter_mut().flat_map(|g| &mut g.items) {
            item.slack = rows.remove(&item.id.0);
        }
    }

    fn slack_row(&self, item: &Item, section: is::SlackSection) -> is::SlackRow {
        let row = slack_told::Row::of(item, settings::is_on(Key::SLACK_THREADS));
        let people = row.people.iter();
        is::SlackRow {
            section,
            place: item.data["where"].as_str().unwrap_or_default().to_string(),
            by: self.slack_person(&row.root.user, &row.root.from),
            text: row.root.text,
            started: row.is_older.then(|| millis(&row.root.ts)),
            people: people
                .map(|(user, name)| self.slack_person(user, name))
                .collect(),
            replies: count(row.replies),
            new: count(row.new),
            mine: slack_board::is_mine(item),
            answered: row.is_answered,
            reaction: reaction_of(item),
            mark_failed: item.data["mark_failed"].as_str().map(str::to_string),
            thread_at: self.part::<Day>().slack_told_at(item),
        }
    }

    pub(super) fn slack_thread(
        &mut self,
        audience: Audience,
        id: &wire::ItemId,
    ) -> Result<Option<Reply>, String> {
        if audience == Audience::Phone {
            return Err("The phone isn't sent that.".into());
        }
        let view = self.view_now(slack_view::ID.key());
        let view = view.ok_or("The Slack view is off.")?;
        let mut items = view.data.items.iter();
        let item = items.find(|i| history::own_id(i) == id.0);
        let item = item.ok_or("It is no longer listed.")?;
        let (thread, _) = self.thread_told(&view, item, true);
        Ok(Some(Reply::SlackThread { thread }))
    }

    /// A row of `view`, the Slack view or one that stands for it, with its
    /// thread, which with `reads` is read if it isn't kept; and whether more
    /// of it is being read.
    pub(super) fn thread_told(
        &mut self,
        view: &View,
        item: &Item,
        reads: bool,
    ) -> (is::SlackThread, bool) {
        let shown = reads.then_some(item);
        let extras = self.with(|p: &mut Day, ctx| p.slack_extras(ctx, shown, false));
        if reads {
            self.slack_faces(&slack_board::people(view, extras.thread.as_ref()));
        }
        let told = Told::of(item, extras.thread.as_ref(), &Seen::of(&view.data, item));
        let work: Vec<View> = [calendar_view::ID, board_view::TICKETS]
            .iter()
            .filter_map(|id| self.view_now(id.key()))
            .collect();
        let tabs = self.sidebar_all_tabs();
        let said: Vec<_> = told.messages.iter().map(|(said, _)| said).collect();
        let now = util::local_now();
        let work = slack_told::work_of(&said, &work, &tabs, now.time_zone(), util::now_ms());
        let is_reminder = item.data.get("reminder").is_some();
        let reads = reads && settings::is_on(Key::SLACK_THREADS) && !is_reminder;
        let file = |f: &SlackFile| is::SlackFile {
            id: f.id.clone(),
            name: f.name.clone(),
            is_video: f.is_video(),
            kept: extras.kept.contains(&f.id),
            // A video's first frame may be still to come, or fail.
            picture: slack_thread::picture_file(f)
                .filter(|path| path.exists())
                .map(|_| wire::PictureId(format!("{FILE}{}", f.id))),
            failed: extras.unread.get(&f.id).cloned(),
        };
        let messages = told.messages.iter().map(|(said, new)| is::SlackMessage {
            by: self.slack_person(&said.user, &said.from),
            at: millis(&said.ts),
            text: said.text.clone(),
            new: *new,
            reactions: (said.reactions.iter())
                .map(|r| is::SlackReactions {
                    emoji: emoji(&r.name),
                    count: r.count,
                    mine: r.mine,
                })
                .collect(),
            files: said.files.iter().map(file).collect(),
        });
        let thread = is::SlackThread {
            item: wire::ItemId(history::own_id(item)),
            place: item.data["where"].as_str().unwrap_or_default().to_string(),
            replies: count(told.replies),
            messages: messages.collect(),
            reading: reads && extras.thread.is_none() && extras.failed.is_none(),
            kept: extras.thread.is_some(),
            failed: extras.failed,
            tickets: work.tickets.into_iter().map(ticket_of).collect(),
            events: (work.events.into_iter())
                .map(|e| is::SlackEvent {
                    title: e.title,
                    starts: e.starts,
                    ends: e.ends,
                })
                .collect(),
        };
        (thread, extras.reading)
    }

    /// Shows one of a thread's pictures or videos, as a click on it does.
    pub(super) fn slack_file_shown(
        &mut self,
        view: &View,
        item: Option<Item>,
        file: &str,
    ) -> Result<Option<Outcome>, String> {
        let client = self.draws_own_views().ok_or(GONE)?;
        let item = item.filter(|_| view.id == slack_view::ID).ok_or(GONE)?;
        let day = self.part::<Day>();
        let place = day.slack_file_place(&item, file);
        let of = day
            .slack_file(file)
            .filter(|_| place.is_some())
            .ok_or(GONE)?;
        if slack_thread::kept(of).is_none() {
            return Err(format!("{} is still to be read.", of.name));
        }
        self.slack_play_now(client, Some(item), place);
        Ok(Some(Outcome::Done(Done::default())))
    }

    /// What reads someone's photo or a picture in a thread, by the id it was
    /// given here; none for any other picture's.
    pub(super) fn slack_picture(&self, id: &str) -> Option<Reads> {
        if let Some(user) = id.strip_prefix(FACE) {
            let who = Who::new(Service::Slack, user);
            return Some(Box::new(move || {
                match Store::here().read(&who, SystemTime::now()) {
                    Kept::Photo { bytes, .. } => Some((media_of(&bytes)?, bytes)),
                    _ => None,
                }
            }));
        }
        let file = self.part::<Day>().slack_file(id.strip_prefix(FILE)?);
        let file = file.cloned();
        Some(Box::new(move || {
            let bytes = std::fs::read(slack_thread::picture_file(&file?)?).ok()?;
            Some((media_of(&bytes)?, bytes))
        }))
    }
}
