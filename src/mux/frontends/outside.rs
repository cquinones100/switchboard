//! The PRs, the tickets and the notes the tabs are on, as the protocol gives
//! them: from the lookups' facts and the copies the views last read, and
//! whole, with their text, as the phone's views of a tab read them
//! (src/remote/tab_views.rs, tab_reads.rs), a PR or ticket opened read again
//! at most once a minute. Nothing else here looks anything up. A frontend on
//! the computer is sent the PR board's and the Tickets view's too, and the
//! phone a tab's only while its settings show them there.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use switchboard_protocol as wire;
use switchboard_protocol::RequestId;
use switchboard_protocol::action::Target;
use switchboard_protocol::server::Reply;
use switchboard_protocol::state as is;

use super::limits::Audience;
use super::state::Now;
use super::{ConnectionId, Frontends, FrontendsEvent, Later};
use crate::facts::{PrFacts, PrState};
use crate::items::Item;
use crate::mission::view_text::Text;
use crate::mux::TabId;
use crate::mux::part::Ctx;
use crate::mux::server::{Event, Server};
use crate::remote::shown::{Shown, Why};
use crate::remote::tab_reads::Doc;
use crate::remote::tab_views::tab_views_on;
use crate::remote::tab_views::{self, PrRead};
use crate::settings::{self, Key};
use crate::sources;
use crate::tabs::prs::TabPr;
use crate::tickets::Ticket;
use crate::util;
use crate::views::whole;

/// How often the notes' files are looked at again.
const NOTES_EVERY: Duration = Duration::from_secs(2);

/// A note as its file last said.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteRead {
    written: Option<SystemTime>,
    note: is::Note,
}

/// The tabs' notes as last read, and the files of the PRs and tickets read
/// whole, whose reads say when (`remote::tab_reads::Reads`).
#[derive(Default)]
pub(super) struct NotesRead {
    notes: HashMap<String, NoteRead>,
    reading: bool,
    looked: Option<Instant>,
    files: HashMap<String, PathBuf>,
    /// A ticket as it was last read whole, for its line in the list.
    tickets: HashMap<wire::TicketId, is::Ticket>,
    /// What is written in a PR or a ticket an app's own view shows, as it was
    /// last read whole, for the commands that list what is in front.
    texts: HashMap<String, Vec<Text>>,
    /// The tickets whose files are being taken again.
    taking: HashSet<String>,
}

/// The tickets' part of `NotesRead`, as a new build takes it up.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct TicketsRead {
    files: HashMap<String, PathBuf>,
    tickets: Vec<is::Ticket>,
}

impl NotesRead {
    pub fn tickets_read(&self) -> TicketsRead {
        TicketsRead {
            files: self.files.clone(),
            tickets: self.tickets.values().cloned().collect(),
        }
    }

    pub fn take_up(&mut self, read: TicketsRead) {
        self.files = read.files;
        let tickets = read.tickets.into_iter();
        self.tickets = tickets.map(|t| (t.id.clone(), t)).collect();
    }

    /// Whether they differ from the last.
    pub fn answered(&mut self, read: HashMap<String, NoteRead>) -> bool {
        let differs = self.notes != read;
        self.notes = read;
        self.reading = false;
        differs
    }

    fn is_due(&self, wanted: &[String]) -> bool {
        let has_new = wanted.iter().any(|n| !self.notes.contains_key(n));
        let is_old = self.looked.is_none_or(|at| at.elapsed() >= NOTES_EVERY);
        !self.reading && !wanted.is_empty() && (has_new || is_old)
    }
}

pub(crate) const NOT_READ: is::Read = is::Read {
    at: None,
    reading: false,
    failed: None,
};

fn read_of(json: &Value) -> is::Read {
    is::Read {
        at: json["read_at"].as_i64(),
        reading: json["reading"].as_bool().unwrap_or_default(),
        failed: json["failed"].as_str().map(str::to_string),
    }
}

/// A PR from what was read of it, `known` when anything was.
pub(crate) fn pr_of(id: String, pr: &PrRead, known: bool, read: is::Read) -> is::Pr {
    let count = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
    let (passed, failed, running) = pr.checks.unwrap_or_default();
    is::Pr {
        id: wire::PrId(id),
        title: pr.title.clone(),
        url: pr.url.clone(),
        line: tab_views::pr_line(pr, known),
        state: known.then_some(match pr.state {
            PrState::Merged => is::PrState::Merged,
            PrState::Closed => is::PrState::Closed,
            PrState::Open if pr.draft => is::PrState::Draft,
            PrState::Open => is::PrState::Open,
        }),
        in_merge_queue: pr.queued,
        review: match pr.review.as_deref() {
            Some("CHANGES_REQUESTED") => Some(is::Review::ChangesAsked),
            Some("APPROVED") => Some(is::Review::Approved),
            Some("REVIEW_REQUIRED") => Some(is::Review::Needed),
            _ => None,
        },
        checks: is::CheckCounts {
            passed: count(passed),
            failed: count(failed),
            running: count(running),
        },
        read,
    }
}

pub(crate) fn ticket_of(ticket: &Ticket, copy: Option<&Value>, read: is::Read) -> is::WholeTicket {
    let text = |k: &str| {
        copy.and_then(|c| c.get(k))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let said = ticket.read(copy);
    // A copy read says so of a ticket with no description, as null.
    let is_read = ["description", "content", "body"]
        .iter()
        .any(|k| copy.is_some_and(|c| c.get(k).is_some()));
    let (line, standing) = said.state.unzip();
    is::WholeTicket {
        ticket: is::Ticket {
            id: wire::TicketId(ticket.arg()),
            title: text("title").or_else(|| text("name")).unwrap_or_default(),
            url: said.url,
            line: line.unwrap_or_default(),
            state: standing.map(whole::state_of),
            read,
        },
        text: said
            .body
            .map(|t| whole::ticket_text(ticket, t))
            .or_else(|| is_read.then(String::new)),
        about: None,
    }
}

pub(crate) fn note_of(note: &str, text: &str, written: Option<SystemTime>) -> is::Note {
    let boxes = |mark: &str| {
        let lines = text.lines().map(|l| l.trim_start().to_lowercase());
        lines.filter(|l| l.starts_with(mark)).count()
    };
    let (left, done) = (boxes("- [ ] "), boxes("- [x] "));
    let line = match left + done {
        0 => String::new(),
        all => format!("{done} of {all} done"),
    };
    let since = written.and_then(|w| w.duration_since(SystemTime::UNIX_EPOCH).ok());
    is::Note {
        id: wire::NoteId(note.to_string()),
        title: tab_views::note_title(note),
        line,
        state: match (left, done) {
            (0, 0) => is::NoteState::NoChecklist,
            (0, _) => is::NoteState::Done,
            _ => is::NoteState::Open,
        },
        read: is::Read {
            at: since.and_then(|s| i64::try_from(s.as_millis()).ok()),
            ..NOT_READ
        },
    }
}

fn note_file(note: &str) -> PathBuf {
    crate::notes::store::notes_dir().join(note)
}

fn read_notes(notes: Vec<String>, was: &HashMap<String, NoteRead>) -> HashMap<String, NoteRead> {
    let read = |note: String| {
        let file = note_file(&note);
        let written = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        let last = was.get(&note);
        let read = match last.filter(|r| r.written == written) {
            Some(kept) => kept.clone(),
            None => match (std::fs::read_to_string(&file), last) {
                (Ok(text), _) => NoteRead {
                    written,
                    note: note_of(&note, &text, written),
                },
                // There but not read this time: as it was, and read again
                // at the next look.
                (Err(_), Some(last)) if written.is_some() => last.clone(),
                (Err(_), _) => NoteRead {
                    written: None,
                    note: note_of(&note, "", written),
                },
            },
        };
        (note, read)
    };
    notes.into_iter().map(read).collect()
}

/// A PR as the PR board has it.
fn board_read(item: &Item, number: u64) -> PrRead {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let named = format!("#{number} ");
    let is_in = |column: &str| item.group.as_deref() == Some(column);
    PrRead {
        title: item
            .title
            .strip_prefix(&named)
            .unwrap_or(&item.title)
            .to_string(),
        url: text(&item.data["url"]),
        state: if is_in("Merged") {
            PrState::Merged
        } else {
            PrState::Open
        },
        draft: is_in("Draft"),
        queued: is_in(sources::prboard::LANDING),
        review: Some(text(&item.data["review"])).filter(|r| !r.is_empty()),
        // The board knows only how they stand together.
        checks: match item.data["checks"].as_str() {
            Some("failure") => Some((0, 1, 0)),
            Some("pending") => Some((0, 0, 1)),
            Some("success") => Some((1, 0, 0)),
            _ => None,
        },
    }
}

/// What reads a PR, and what the lookups say of it.
struct PrSeen {
    pr: TabPr,
    doc: Option<Doc>,
    facts: Option<PrFacts>,
}

/// Remembers the file a thing was read from, whose reads its line in the
/// list tells of from now on, and the ticket as it was read.
fn read_from(
    tx: &tokio::sync::mpsc::UnboundedSender<Event>,
    id: &str,
    file: &Path,
    ticket: Option<is::Ticket>,
) {
    let (id, file) = (id.to_string(), file.to_path_buf());
    let keep = Later(Box::new(move |server: &mut Server| {
        let known = &mut server.part_mut::<Frontends>().notes;
        known.files.insert(id, file);
        known.tickets.extend(ticket.map(|t| (t.id.clone(), t)));
    }));
    let _ = tx.send(Event::to::<Frontends>(FrontendsEvent::Later(keep)));
}

/// Keeps what is written in what an app's view shows, and nothing else's.
fn texts_from(tx: &tokio::sync::mpsc::UnboundedSender<Event>, id: &str, texts: Vec<Text>) {
    let id = id.to_string();
    let keep = Later(Box::new(move |server: &mut Server| {
        let mut held = std::mem::take(&mut server.part_mut::<Frontends>().notes.texts);
        held.insert(id, texts);
        held.retain(|id, _| server.is_in_an_app_view(id));
        server.part_mut::<Frontends>().notes.texts = held;
    }));
    let _ = tx.send(Event::to::<Frontends>(FrontendsEvent::Later(keep)));
}

impl Frontends {
    /// What is written in a PR or a ticket an app's own view shows.
    pub(crate) fn texts_of(&self, id: &str) -> &[Text] {
        self.notes.texts.get(id).map_or(&[], Vec::as_slice)
    }
}

impl Server {
    // ── What a tab is on ────────────────────────────────────────────────────

    pub(super) fn pr_of_tab(&self, audience: Audience, tab: TabId) -> Option<TabPr> {
        let is_shown =
            settings::is_on(Key::GITHUB) && (audience == Audience::Full || tab_views_on());
        let pr = is_shown.then(|| self.tab_current_pr(tab)).flatten()?;
        if pr.repo.is_some() {
            return Some(pr);
        }
        // Named by its repository where only its lookup knows it, so a PR
        // two tabs follow is one.
        let named = Shown::pr_facts(self, tab, &pr)
            .and_then(|f| TabPr::parse(&format!("{}#{}", f.repo, f.number)));
        Some(named.unwrap_or(pr))
    }

    /// The PR a frontend on the computer shows for a tab.
    pub(in crate::mux) fn frontend_pr_of(&self, tab: TabId) -> Option<wire::PrId> {
        self.pr_of_tab(Audience::Full, tab)
            .map(|pr| wire::PrId(pr.key()))
    }

    pub(super) fn ticket_of_tab(&self, audience: Audience, tab: TabId) -> Option<Ticket> {
        let is_shown = audience == Audience::Full || tab_views_on();
        is_shown.then(|| Shown::tab_ticket(self, tab)).flatten()
    }

    pub(super) fn note_of_tab(&self, audience: Audience, tab: TabId) -> Option<String> {
        let is_shown =
            audience == Audience::Full || tab_views_on() && settings::is_on(Key::PHONE_TAB_NOTE);
        is_shown.then(|| self.note_for(tab)).flatten()
    }

    fn tabs_on(&self, audience: Audience, now: &mut Now) -> Vec<TabId> {
        let listed = now.listed(self);
        let seen = Self::tabs_seen(&listed, audience);
        seen.iter().map(|(_, t)| t.id).collect()
    }

    /// The first tab an audience sees that has a thing.
    fn tab_with(&self, audience: Audience, has: impl Fn(TabId) -> bool) -> Option<TabId> {
        let tabs = self.tabs_on(audience, &mut Now::default());
        tabs.into_iter().find(|tab| has(*tab))
    }

    /// When a PR or a ticket read whole was read, and whether it is being
    /// read again.
    pub(in crate::mux) fn read_now(&self, id: &str) -> Option<is::Read> {
        let file = self.part::<Frontends>().notes.files.get(id)?;
        Some(read_of(&self.part::<Shown>().read_said(file)))
    }

    /// Whether this is the file a PR or a ticket is read whole into.
    pub(in crate::mux) fn is_read_into(&self, id: &str, file: &Path) -> bool {
        let files = &self.part::<Frontends>().notes.files;
        files.get(id).is_some_and(|its| its == file)
    }

    /// `read_again` for a frontend on the computer.
    pub(in crate::mux) fn frontend_reads_again(
        &mut self,
        on: &Target,
        why: Why,
    ) -> Result<(), String> {
        self.read_again(Audience::Full, on, why)
    }

    /// `frontend_reads_again` once what runs now is done, for what a part
    /// asks for as it runs, which the finding of its tab may ask in turn.
    pub(in crate::mux) fn frontend_reads_soon(&self, on: Target) {
        let read = Later(Box::new(move |server: &mut Server| {
            // Refused (its service off, it went), it stays as last read.
            let _ = server.frontend_reads_again(&on, Why::Asked);
        }));
        let event = Event::to::<Frontends>(FrontendsEvent::Later(read));
        let _ = self.tx.send(event);
    }

    /// Whether the last read of a PR or a ticket whole failed.
    pub(in crate::mux) fn last_read_failed(&self, on: &Target) -> bool {
        let id = match on {
            Target::Pr { pr } => &pr.0,
            Target::Ticket { ticket } => &ticket.0,
            _ => return false,
        };
        self.read_now(id).is_some_and(|r| r.failed.is_some())
    }

    // ── The lists ───────────────────────────────────────────────────────────

    pub(super) fn prs_part(&mut self, audience: Audience, now: &mut Now) -> Vec<is::Pr> {
        let mut prs: Vec<is::Pr> = Vec::new();
        for tab in self.tabs_on(audience, now) {
            let Some(pr) = self.pr_of_tab(audience, tab) else {
                continue;
            };
            let id = pr.key();
            if prs.iter().any(|p| p.id.0 == id) {
                continue;
            }
            let facts = Shown::pr_facts(self, tab, &pr);
            // Its line is the lookups', whenever its whole copy was read.
            let read = is::Read {
                at: facts.and_then(|f| self.part::<sources::Sources>().pr_read_at(&f.url)),
                ..self.read_now(&id).unwrap_or(NOT_READ)
            };
            let said = tab_views::read_pr(facts, None);
            prs.push(pr_of(id, &said, facts.is_some(), read));
        }
        if audience == Audience::Full && settings::is_on(Key::GITHUB) {
            self.boards_prs(&mut prs);
        }
        // Listed with GitHub off too, whose reads then say so.
        if audience == Audience::Full {
            self.landings_prs(&mut prs);
        }
        prs
    }

    /// The PR board's that no tab follows.
    fn boards_prs(&self, prs: &mut Vec<is::Pr>) {
        let read = self.part::<sources::Sources>();
        let board = read.view(sources::PRS);
        for item in board.into_iter().flat_map(|v| &v.items) {
            let pr = &item.data["pr"];
            let (Some(repo), Some(number)) = (pr["repo"].as_str(), pr["number"].as_u64()) else {
                continue;
            };
            let id = format!("{repo}#{number}");
            if prs.iter().any(|p| p.id.0 == id) {
                continue;
            }
            let read = board_read(item, number);
            let when = is::Read {
                at: None,
                ..self.read_now(&id).unwrap_or(NOT_READ)
            };
            prs.push(pr_of(id, &read, true, when));
        }
    }

    /// The Landing view's in neither, anyone's in a queue among them, so
    /// one read beside the view says when its read has answered.
    fn landings_prs(&mut self, prs: &mut Vec<is::Pr>) {
        let landing = self.landing_view(true).into_iter();
        for item in landing.flat_map(|view| view.items) {
            let id = super::views::pr_about(&item).map(|id| id.0);
            let Some(id) = id.filter(|id| prs.iter().all(|p| p.id.0 != *id)) else {
                continue;
            };
            let when = self.read_now(&id).unwrap_or(NOT_READ);
            prs.push(pr_of(id, &tab_views::read_pr(None, None), false, when));
        }
    }

    /// A PR as the board has it, for an audience sent the board's.
    fn board_pr(&self, audience: Audience, pr: &TabPr) -> Option<PrRead> {
        let is_shown = audience == Audience::Full && settings::is_on(Key::GITHUB);
        let read = self.part::<sources::Sources>();
        let board = read.view(sources::PRS).filter(|_| is_shown)?;
        let repo = pr.repo.as_ref()?.to_string();
        let is_it = |i: &&Item| {
            let of = &i.data["pr"];
            of["repo"].as_str() == Some(repo.as_str()) && of["number"].as_u64() == Some(pr.number)
        };
        let item = board.items.iter().find(is_it)?;
        Some(board_read(item, pr.number))
    }

    pub(super) fn tickets_part(&mut self, audience: Audience, now: &mut Now) -> Vec<is::Ticket> {
        let mut tickets: Vec<Ticket> = Vec::new();
        for tab in self.tabs_on(audience, now) {
            let ticket = self.ticket_of_tab(audience, tab);
            tickets.extend(ticket.filter(|t| !tickets.contains(t)));
        }
        // The last lookup's stay held once it is turned off.
        if audience == Audience::Full && sources::enabled(sources::TICKETS) {
            for held in self.tickets_held() {
                let ticket = held["identifier"].as_str().and_then(Ticket::parse);
                tickets.extend(ticket.filter(|t| !tickets.contains(t)));
            }
        }
        // Each read beside its notification, whoever's it is.
        if audience == Audience::Full && sources::enabled(sources::INBOX) {
            let inbox = self.part::<sources::Sources>().view(sources::INBOX);
            for item in inbox.map_or(&[][..], |view| &view.items) {
                let ticket = item.data["ticket"].as_str().and_then(Ticket::parse);
                tickets.extend(ticket.filter(|t| !tickets.contains(t)));
            }
        }
        // Autopilot's that were asked for whole, which say once they are read.
        if audience == Audience::Full {
            let asked = self.autopilots_tickets().into_iter();
            let asked = asked.filter(|t| self.read_now(&t.arg()).is_some());
            for ticket in asked.collect::<Vec<_>>() {
                if !tickets.contains(&ticket) {
                    tickets.push(ticket);
                }
            }
        }
        self.tickets_read_since(&tickets);
        let known = &self.part::<Frontends>().notes.tickets;
        tickets
            .iter()
            .map(|ticket| {
                let held = self.ticket_held(&ticket.short());
                let read = self.read_now(&ticket.arg()).unwrap_or(NOT_READ);
                let listed = ticket_of(ticket, held, read.clone()).ticket;
                match known.get(&listed.id) {
                    Some(last) if held.is_none() => is::Ticket {
                        read,
                        ..last.clone()
                    },
                    _ => listed,
                }
            })
            .collect()
    }

    /// Takes the tickets no lookup holds from their files again, in the
    /// background, once they have been read since: a read asked for answers
    /// into the file.
    fn tickets_read_since(&mut self, tickets: &[Ticket]) {
        let mut stale = Vec::new();
        for ticket in tickets {
            let id = ticket.arg();
            let Some(read) = self.read_now(&id).filter(|r| !r.reading) else {
                continue;
            };
            let known = &self.part::<Frontends>().notes;
            let taken = known.tickets.get(&wire::TicketId(id.clone()));
            let is_new = read.at.is_some() && taken.is_none_or(|t| t.read.at != read.at);
            if is_new
                && self.ticket_held(&ticket.short()).is_none()
                && !known.taking.contains(&id)
                && let Some(file) = known.files.get(&id)
            {
                stale.push((ticket.clone(), id, file.clone(), read));
            }
        }
        for (ticket, id, file, read) in stale {
            let known = &mut self.part_mut::<Frontends>().notes;
            known.taking.insert(id.clone());
            let tx = self.tx.clone();
            tokio::task::spawn_blocking(move || {
                let taken = ticket_of(&ticket, util::read_json(&file).as_ref(), read).ticket;
                let keep = Later(Box::new(move |server: &mut Server| {
                    let known = &mut server.part_mut::<Frontends>().notes;
                    known.taking.remove(&id);
                    known.tickets.insert(taken.id.clone(), taken);
                }));
                let _ = tx.send(Event::to::<Frontends>(FrontendsEvent::Later(keep)));
            });
        }
    }

    /// The tabs' notes as last read, their files looked at again in the
    /// background: none until each has been read once.
    pub(super) fn notes_part(
        &mut self,
        audience: Audience,
        now: &mut Now,
    ) -> Option<Vec<is::Note>> {
        let mut of = |audience: Audience| -> Vec<String> {
            let mut notes: Vec<String> = Vec::new();
            for tab in self.tabs_on(audience, now) {
                let note = self.note_of_tab(audience, tab);
                notes.extend(note.filter(|n| !notes.contains(n)));
            }
            notes
        };
        let wanted = of(audience);
        // Every tab's, so one audience's reading keeps the other's.
        let every = of(Audience::Full);
        if self.part::<Frontends>().notes.is_due(&every) {
            let known = &mut self.part_mut::<Frontends>().notes;
            known.reading = true;
            known.looked = Some(Instant::now());
            let was = known.notes.clone();
            let tx = self.tx.clone();
            tokio::task::spawn_blocking(move || {
                let read = FrontendsEvent::Notes(read_notes(every, &was));
                let _ = tx.send(Event::to::<Frontends>(read));
            });
        }
        let read = &self.part::<Frontends>().notes.notes;
        wanted
            .iter()
            .map(|n| read.get(n).map(|r| r.note.clone()))
            .collect()
    }

    // ── One whole ───────────────────────────────────────────────────────────

    fn pr_seen(&mut self, audience: Audience, id: &wire::PrId) -> Result<PrSeen, String> {
        let tab = self.tab_with(audience, |tab| {
            let pr = self.pr_of_tab(audience, tab);
            pr.is_some_and(|pr| pr.key() == id.0)
        });
        if let Some(tab) = tab
            && let Some(pr) = self.pr_of_tab(audience, tab)
        {
            return Ok(PrSeen {
                doc: Shown::pr_doc(self, tab),
                facts: Shown::pr_facts(self, tab, &pr).cloned(),
                pr,
            });
        }
        let listed = self.prs_part(audience, &mut Now::default());
        let is_listed = listed.iter().any(|p| p.id == *id)
            || audience == Audience::Full && self.is_in_an_app_view(&id.0);
        let pr = TabPr::parse(&id.0).filter(|_| is_listed);
        let pr = pr.ok_or("That PR isn't one of yours or a tab's.")?;
        let repo = pr.repo.clone();
        Ok(PrSeen {
            doc: repo.map(|repo| Doc::Numbered(repo, pr.number)),
            facts: None,
            pr,
        })
    }

    fn ticket_seen(&mut self, audience: Audience, id: &wire::TicketId) -> Result<Ticket, String> {
        let listed = self.tickets_part(audience, &mut Now::default());
        let is_listed = listed.iter().any(|t| t.id == *id)
            || audience == Audience::Full
                && (self.is_in_an_app_view(&id.0) || self.is_autopilots(&id.0));
        Ticket::parse(&id.0)
            .filter(|_| is_listed)
            .ok_or_else(|| "That ticket isn't one of yours or a tab's.".into())
    }

    /// Whether an audience sees a PR, a ticket or a note, or why not.
    pub(super) fn outside_seen(&mut self, audience: Audience, on: &Target) -> Result<(), String> {
        match on {
            Target::Pr { pr } => self.pr_seen(audience, pr).map(|_| ()),
            Target::Ticket { ticket } => self.ticket_seen(audience, ticket).map(|_| ()),
            Target::Note { note } => self.note_seen(audience, note),
            _ => Ok(()),
        }
    }

    fn note_seen(&self, audience: Audience, id: &wire::NoteId) -> Result<(), String> {
        if audience == Audience::Full && self.is_autopilots(&id.0) {
            return Ok(());
        }
        let has = |tab| self.note_of_tab(audience, tab).as_ref() == Some(&id.0);
        let tab = self.tab_with(audience, has);
        tab.map(|_| ())
            .ok_or("That note isn't a tab's or autopilot's.".into())
    }

    pub(super) fn whole_pr(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        request: RequestId,
        id: &wire::PrId,
    ) -> Result<Option<Reply>, String> {
        let PrSeen { pr, doc, facts } = self.pr_seen(audience, id)?;
        let board = self.board_pr(audience, &pr);
        let url = facts.as_ref().map(|f| &f.url);
        let url = url.or(board.as_ref().map(|b| &b.url));
        let url = url.cloned().unwrap_or_default();
        let body = self.pr_body_held(&url);
        let facts_at = self.part::<sources::Sources>().pr_read_at(&url);
        let reader = self.part::<Shown>().reader(self, Why::Shown);
        let (tx, id) = (self.tx.clone(), id.0.clone());
        self.frontend_reads(to, request, move || {
            let file = doc.as_ref().and_then(Doc::file);
            let read = doc.zip(file.as_deref()).map(|(d, f)| reader.read(d, f));
            if let Some(file) = &file {
                read_from(&tx, &id, file, None);
            }
            let mut read = read.as_ref().map_or(NOT_READ, read_of);
            let copy = file
                .as_deref()
                .and_then(util::read_json)
                .filter(|c| tab_views::is_of(c, pr.number));
            let copy_is_newer = copy.is_some() && facts_at.is_some_and(|at| read.at > Some(at));
            let facts = facts.filter(|_| copy.is_none() || !copy_is_newer);
            if facts.is_some() {
                read.at = facts_at;
            }
            let is_read = facts.is_some() || copy.is_some();
            let board = board.filter(|_| !is_read);
            let known = is_read || board.is_some();
            let said = board.unwrap_or_else(|| tab_views::read_pr(facts.as_ref(), copy.as_ref()));
            // A view that names them has the copy's though a lookup has
            // counted others since, until it is read again.
            let agrees = audience == Audience::Full
                || !tab_views::checks_named(&said, copy.as_ref()).is_empty();
            let checks = copy.as_ref().filter(|_| agrees).map(whole::checks);
            let about = copy.as_ref().filter(|_| audience == Audience::Full);
            let text = copy.as_ref().and_then(|c| c["body"].as_str());
            let whole = is::WholePr {
                text: text.map(str::to_string).or(body),
                checks: checks.unwrap_or_default(),
                about: about.map(whole::pr_about),
                pr: pr_of(id.clone(), &said, known, read),
            };
            if whole.about.is_some() {
                texts_from(&tx, &id, whole::pr_texts(&whole));
            }
            Ok(Reply::Pr {
                pr: Box::new(whole),
            })
        });
        Ok(None)
    }

    pub(super) fn whole_ticket(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        request: RequestId,
        id: &wire::TicketId,
    ) -> Result<Option<Reply>, String> {
        let ticket = self.ticket_seen(audience, id)?;
        let held = self.ticket_held(&ticket.short()).cloned();
        let reader = self.part::<Shown>().reader(self, Why::Shown);
        let tx = self.tx.clone();
        self.frontend_reads(to, request, move || {
            let file = ticket.cache_file();
            let mut read = read_of(&reader.read(Doc::Ticket(ticket.clone()), &file));
            let whole_copy = util::read_json(&file);
            // What the Tickets view holds has none of it.
            let about = whole_copy.as_ref().filter(|_| audience == Audience::Full);
            let about = about.and_then(|c| whole::ticket_about(&ticket, c));
            let copy = tab_views::newer(held, whole_copy.clone());
            // The time is the file's, which isn't the copy given.
            if copy != whole_copy {
                read.at = None;
            }
            let whole = is::WholeTicket {
                about,
                ..ticket_of(&ticket, copy.as_ref(), read)
            };
            read_from(&tx, &ticket.arg(), &file, Some(whole.ticket.clone()));
            if let Some(about) = &whole.about {
                let texts = whole::ticket_texts(whole.text.as_deref(), about);
                texts_from(&tx, &ticket.arg(), texts);
            }
            Ok(Reply::Ticket {
                ticket: Box::new(whole),
            })
        });
        Ok(None)
    }

    pub(super) fn whole_note(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        request: RequestId,
        id: &wire::NoteId,
    ) -> Result<Option<Reply>, String> {
        self.note_seen(audience, id)?;
        let note = id.0.clone();
        self.frontend_reads(to, request, move || {
            let file = note_file(&note);
            let text = std::fs::read_to_string(&file)
                .map_err(|_| "The note couldn't be read.".to_string())?;
            let written = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            Ok(Reply::Note {
                note: is::WholeNote {
                    note: note_of(&note, &text, written),
                    text: crate::notes::id::strip(&text).to_string(),
                },
            })
        });
        Ok(None)
    }

    // ── Pictures ────────────────────────────────────────────────────────────

    /// Whether an audience is sent a picture a Claude showed, of a pane it
    /// sees.
    fn is_sent_shown(&self, audience: Audience, name: &str) -> bool {
        let shown_in = self.part::<crate::remote::shown::Shown>().showing(name);
        let sees = |pane: &crate::mux::PaneId| {
            let looks = self.looks_in(audience, *pane);
            self.seen_pane(audience, *pane).is_ok()
                && looks.iter().any(|l| l.images.iter().any(|i| i == name))
        };
        shown_in.iter().any(sees)
    }

    pub(super) fn whole_picture(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        request: RequestId,
        id: wire::PictureId,
    ) -> Result<Option<Reply>, String> {
        use crate::remote::images;
        if audience == Audience::Full
            && let Some(of_pane) = self.pane_picture(&id.0)
        {
            let png = of_pane?;
            self.frontend_reads(to, request, move || {
                Ok(Reply::Picture {
                    media: "image/png".into(),
                    data: util::base64(&png()?),
                    picture: id,
                })
            });
            return Ok(None);
        }
        if audience == Audience::Full
            && let Some(read) = self.slack_picture(&id.0)
        {
            self.frontend_reads(to, request, move || {
                let (media, bytes) = read().ok_or("That picture is gone.")?;
                Ok(Reply::Picture {
                    media,
                    data: util::base64(&bytes),
                    picture: id,
                })
            });
            return Ok(None);
        }
        // Beside those, a phone reads only the pictures sent to a Claude.
        let may_be_shown = audience == Audience::Full || self.is_sent_shown(audience, &id.0);
        self.frontend_reads(to, request, move || {
            let bytes = images::path_of(&images::dir(), &id.0)
                .and_then(|p| std::fs::read(p).ok())
                .ok_or("That picture is gone.")?;
            if !may_be_shown && images::name_of_copy(&bytes).as_ref() == Some(&id.0) {
                return Err("The phone isn't sent that picture.".into());
            }
            Ok(Reply::Picture {
                media: images::content_type(&id.0).to_string(),
                data: util::base64(&bytes),
                picture: id,
            })
        });
        Ok(None)
    }

    /// A picture sent for a Claude, kept until a message names it.
    pub(super) fn frontend_picture(&mut self, to: ConnectionId, request: RequestId, data: String) {
        use crate::remote::images;
        self.frontend_reads(to, request, move || {
            let bytes = util::unbase64(data.as_bytes()).ok_or("That picture couldn't be read.")?;
            let random = util::random_bytes(16).ok_or("There is no randomness to name it by.")?;
            images::prune(&images::dir(), SystemTime::now());
            let kept = images::save(&images::dir(), &bytes, &random);
            Ok(Reply::Kept {
                picture: wire::PictureId(kept.map_err(|e| e.to_string())?),
            })
        });
    }

    /// What reads a PR or a ticket again and its id, or why it can't be.
    pub(super) fn read_again_by(
        &mut self,
        audience: Audience,
        on: &Target,
    ) -> Result<(String, Doc), String> {
        let (id, doc) = match on {
            Target::Pr { pr } => (pr.0.clone(), self.pr_seen(audience, pr)?.doc),
            Target::Ticket { ticket } => {
                let named = self.ticket_seen(audience, ticket)?;
                (ticket.0.clone(), Some(Doc::Ticket(named)))
            }
            _ => return Err("Only a PR or a ticket is read again.".into()),
        };
        let doc = doc.ok_or("Its repository isn't known.")?;
        match doc.refused() {
            Some(why) => Err(why),
            None => Ok((id, doc)),
        }
    }

    /// A PR or a ticket read again now, its list saying how that goes.
    pub(super) fn read_again(
        &mut self,
        audience: Audience,
        on: &Target,
        why: Why,
    ) -> Result<(), String> {
        let (id, doc) = self.read_again_by(audience, on)?;
        let reader = self.part::<Shown>().reader(self, why);
        let tx = self.tx.clone();
        // Finding a branch's file reads git's own.
        tokio::task::spawn_blocking(move || {
            if let Some(file) = doc.file() {
                reader.read(doc, &file);
                read_from(&tx, &id, &file, None);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pr_no_tab_follows_is_read_from_its_board() {
        let item: Item = serde_json::from_value(serde_json::json!({
            "id": "pr", "title": "#41 Time the redraw", "group": "Draft",
            "data": { "url": "https://example.com/41", "checks": "failure", "review": "APPROVED" },
        }))
        .unwrap();
        let read = board_read(&item, 41);
        assert_eq!((read.title.as_str(), read.draft), ("Time the redraw", true));
        assert_eq!(read.url, "https://example.com/41");
        assert_eq!(read.checks, Some((0, 1, 0)));
        assert_eq!(read.review.as_deref(), Some("APPROVED"));
    }

    #[test]
    fn a_notes_checklist_says_where_it_stands() {
        let said = |text: &str| {
            let note = note_of("work/Plans.md", text, None);
            (note.title, note.line, note.state)
        };
        assert_eq!(
            said("# Plans\n\n- [ ] one\n  - [x] two\n"),
            ("Plans".into(), "1 of 2 done".into(), is::NoteState::Open)
        );
        assert_eq!(said("- [X] one").2, is::NoteState::Done);
        assert_eq!(said("words").2, is::NoteState::NoChecklist);
    }
}
