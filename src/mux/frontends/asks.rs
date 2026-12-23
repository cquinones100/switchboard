//! The server's questions to a frontend: one an action asks before it does
//! anything (closing a tab whose program is on another screen, an option
//! mission control asks about), which the frontend that ran it answers, and
//! the code of a phone being paired, asked for where you are.
//!
//! A phone asks to be paired from the phone, and the code it shows is typed
//! on the computer, so its question goes to the frontend used last there: a
//! protocol frontend, or a terminal or the macOS app, whose box asks for it
//! as it always has (`phone::serve::pair_ask`). What comes of it is the
//! job's end.

use std::time::Duration;

use switchboard_protocol::action::{
    Answer, Asked, Choice, Done, End, Job, Outcome, Question, Target, names,
};
use switchboard_protocol::frontend::{Frontend, Run};
use switchboard_protocol::{JobId, QuestionId, RequestId, ServerMessage};

use pairing::{PAIRING, pair_answered, pair_ask};

use super::{ConnectionId, Frontends};
use crate::mux::part::Ctx;
use crate::mux::server::{Event, Server};
use crate::mux::{PaneId, TabId};
use crate::util;

/// How long a job is listed once it has ended.
const ENDED: Duration = Duration::from_secs(60);

#[cfg(feature = "phone")]
mod pairing {
    pub(super) use crate::phone::serve::{pair_answered, pair_ask};

    /// How long a pairing's question is asked: as long as its code is good.
    pub const PAIRING: std::time::Duration =
        std::time::Duration::from_millis(crate::phone::pairing::CODE_LIFE_MS as u64);
}

/// A build without the phone app, which pairs none.
#[cfg(not(feature = "phone"))]
mod pairing {
    use crate::mux::part::Ctx;

    pub const PAIRING: std::time::Duration = std::time::Duration::ZERO;
    const NO_PHONE: &str = "This build has no phone app.";

    pub fn pair_ask(
        _: &mut dyn Ctx,
        _: &str,
        _: impl FnOnce(&mut dyn Ctx, Result<String, String>) + Send + 'static,
    ) -> Result<(), String> {
        Err(NO_PHONE.into())
    }

    pub fn pair_answered(_: Option<&str>) -> Result<String, String> {
        Err(NO_PHONE.into())
    }
}

/// A question not answered yet, and what its answer does.
pub(super) struct Pending {
    to: ConnectionId,
    question: Question,
    then: Then,
}

impl Pending {
    /// Whether it was put to a connection.
    pub fn is_for(&self, id: ConnectionId) -> bool {
        self.to == id
    }
}

enum Then {
    /// The action it held back, run on a yes.
    Run(Run),
    /// The code of the phone a job pairs.
    Pair { job: JobId, device: String },
}

/// The value of the choice that is a yes.
const YES: &str = "yes";

/// What an action asks before it does anything.
pub(super) struct YesOrNo {
    pub words: String,
    /// What a yes acts on, a line each.
    pub list: Vec<String>,
    pub no: &'static str,
    pub yes: &'static str,
    /// Whether a yes ends something.
    pub ends: bool,
}

impl YesOrNo {
    pub fn plain(words: String) -> YesOrNo {
        YesOrNo {
            words,
            list: Vec::new(),
            no: "No",
            yes: "Yes",
            ends: false,
        }
    }
}

fn closing(value: &str, words: &str) -> Choice {
    Choice {
        value: value.into(),
        words: words.into(),
        detail: String::new(),
        group: None,
    }
}

impl Server {
    /// Holds an action back behind a question for the frontend that ran it.
    pub(super) fn frontend_asks(&mut self, to: ConnectionId, run: &Run, asked: YesOrNo) -> Outcome {
        let f = self.part_mut::<Frontends>();
        let id = f.number();
        let question = Question {
            id: QuestionId(id),
            words: asked.words,
            list: asked.list,
            about: run.on.clone(),
            takes: Asked::Choices {
                choices: vec![closing("no", asked.no), closing(YES, asked.yes)],
            },
            yes: Some(YES.into()),
            ends: asked.ends,
        };
        let pending = Pending {
            to,
            question: question.clone(),
            then: Then::Run(run.clone()),
        };
        f.questions.insert(id, pending);
        Outcome::Asks { question }
    }

    pub(super) fn frontend_answered(
        &mut self,
        id: ConnectionId,
        request: RequestId,
        question: QuestionId,
        answer: Answer,
    ) -> Option<Outcome> {
        let f = self.part_mut::<Frontends>();
        let is_its_own = f.questions.get(&question.0).is_some_and(|p| p.to == id);
        let pending = is_its_own
            .then(|| f.questions.remove(&question.0))
            .flatten();
        let Some(pending) = pending else {
            let why = "That question has gone.".into();
            return Some(Outcome::Refused { why });
        };
        match pending.then {
            Then::Run(run) => {
                let is_yes = matches!(answer, Answer::Choice { value } if value == YES);
                if !is_yes {
                    return Some(Outcome::Done(Done::default()));
                }
                let audience = self.part::<Frontends>().connections.get(&id)?.audience();
                self.frontend_run(id, audience, &Run { request, ..run }, true)
            }
            Then::Pair { job, .. } => {
                let code = match &answer {
                    Answer::Words { text } => Some(text.as_str()),
                    _ => None,
                };
                let came = pair_answered(code);
                self.frontend_job_ends(&job, came.clone());
                Some(match came {
                    Err(why) if code.is_some() => Outcome::Refused { why },
                    Ok(say) | Err(say) => Outcome::Done(Done {
                        say: Some(say),
                        ..Done::default()
                    }),
                })
            }
        }
    }

    /// A connection's questions, gone with it: an action's is never a yes,
    /// and a pairing's is asked where you are now.
    pub(super) fn frontend_questions_dropped(&mut self, id: ConnectionId) {
        let f = self.part_mut::<Frontends>();
        let its = f.questions.extract_if(.., |_, pending| pending.to == id);
        let dropped: Vec<Pending> = its.map(|(_, pending)| pending).collect();
        for pending in dropped {
            if let Then::Pair { job, device } = pending.then
                && let Err(why) = self.frontend_pair_asked(&job, &device)
            {
                self.frontend_job_ends(&job, Err(why));
            }
        }
    }

    /// Takes down the questions about a tab or a pane that has closed since,
    /// as when its close was answered in a terminal.
    pub(super) fn frontend_questions_settled(&mut self) {
        let is_open = |on: &Target| match on {
            Target::Tab { tab } => self.tabs.contains_key(&TabId(tab.0)),
            Target::Pane { pane } => self.panes.contains_key(&PaneId(pane.0)),
            _ => true,
        };
        let asked = self.part::<Frontends>().questions.iter();
        let over: Vec<u64> = asked
            .filter(|(_, pending)| !is_open(&pending.question.about))
            .map(|(id, _)| *id)
            .collect();
        for id in over {
            if let Some(pending) = self.part_mut::<Frontends>().questions.remove(&id) {
                let question = pending.question.id;
                self.frontend_send(pending.to, ServerMessage::QuestionGone { question });
            }
        }
    }

    // ── Pairing a phone ─────────────────────────────────────────────────────

    /// Asks for the code `device` shows: the job that goes on until it is
    /// typed, refused or too old.
    pub(super) fn frontend_pairs(&mut self, device: &str) -> Result<JobId, String> {
        let f = self.part_mut::<Frontends>();
        let job = JobId(f.number());
        self.frontend_pair_asked(&job, device)?;
        self.part_mut::<Frontends>().jobs.push(Job {
            id: job.clone(),
            action: Some(names::PAIR_PHONE.into()),
            about: Target::Nothing,
            words: format!("Pair {device}"),
            step: "Waiting for the code it shows".into(),
            progress: None,
            started: util::now_ms(),
            end: None,
        });
        let gives_up = job.clone();
        let too_old = move |ctx: &mut Server| {
            ctx.frontend_job_ends(&gives_up, Err("The code ran out.".into()));
        };
        self.frontends_later(PAIRING, too_old);
        Ok(job)
    }

    fn frontend_pair_asked(&mut self, job: &JobId, device: &str) -> Result<(), String> {
        let Some(to) = self.frontend_used_last_here() else {
            let job = job.clone();
            let ended = move |ctx: &mut dyn Ctx, came: Result<String, String>| {
                ctx.frontend_job_over(job, came);
            };
            return pair_ask(self, device, ended).map(|_| ());
        };
        let f = self.part_mut::<Frontends>();
        let id = f.number();
        let question = Question {
            id: QuestionId(id),
            words: format!(
                "{device}, signed in to Tailscale as you, wants to use your Claude tabs from the phone app. Type the code it shows."
            ),
            list: Vec::new(),
            about: Target::Job { job: job.clone() },
            takes: Asked::Words,
            yes: None,
            ends: false,
        };
        let pending = Pending {
            to,
            question: question.clone(),
            then: Then::Pair {
                job: job.clone(),
                device: device.to_string(),
            },
        };
        f.questions.insert(id, pending);
        self.frontend_send(to, ServerMessage::Question { question });
        Ok(())
    }

    /// The frontend on the computer, when it was used after every terminal.
    /// The macOS app's window is a native client too, so what was typed there
    /// was typed in the app.
    fn frontend_used_last_here(&self) -> Option<ConnectionId> {
        let latest = self.latest_client().map(|c| &self.clients[&c]);
        let is_in_the_app = latest.is_some_and(|c| c.native.is_some());
        let connections = self.part::<Frontends>().connections.iter();
        let here = connections.filter(|(_, c)| c.on_the_computer());
        let used = |(id, c): (&ConnectionId, &super::Connection)| (c.used, *id);
        if is_in_the_app {
            let app = here.clone().filter(|(_, c)| c.frontend == Frontend::Mac);
            if let Some((_, app)) = app.map(used).max() {
                return Some(app);
            }
        }
        let (at, last) = here.map(used).max()?;
        latest
            .is_none_or(|t| at >= Some(t.activity))
            .then_some(last)
    }

    /// `frontend_job_ends`, for a part that reaches the server through `Ctx`.
    pub(crate) fn frontend_job_over(&mut self, job: JobId, came: Result<String, String>) {
        self.frontend_job_ends(&job, came);
    }

    /// A job's end, once: its question taken down, and itself a while after.
    fn frontend_job_ends(&mut self, job: &JobId, came: Result<String, String>) {
        let f = self.part_mut::<Frontends>();
        let mut going = f.jobs.iter_mut();
        let Some(ended) = going.find(|j| j.id == *job && j.end.is_none()) else {
            return;
        };
        ended.step = String::new();
        ended.end = Some(match came {
            Ok(say) => End::Done(Done {
                say: Some(say),
                ..Done::default()
            }),
            Err(why) => End::Failed { why },
        });
        let asked = f.questions.extract_if(
            ..,
            |_, pending| matches!(&pending.then, Then::Pair { job: of, .. } if of == job),
        );
        let asked: Vec<Pending> = asked.map(|(_, pending)| pending).collect();
        for pending in asked {
            let question = pending.question.id;
            self.frontend_send(pending.to, ServerMessage::QuestionGone { question });
        }
        self.frontend_job_leaves(job);
        self.frontends_changed();
    }

    /// Takes a job that has ended off the list, in a while.
    pub(super) fn frontend_job_leaves(&self, job: &JobId) {
        let gone = job.clone();
        self.frontends_later(ENDED, move |server| {
            let jobs = &mut server.part_mut::<Frontends>().jobs;
            jobs.retain(|j| j.id != gone);
        });
    }

    /// Runs something on the server's task after a while.
    pub(super) fn frontends_later(
        &self,
        after: Duration,
        run: impl FnOnce(&mut Server) + Send + 'static,
    ) {
        let event = super::FrontendsEvent::Later(super::Later(Box::new(run)));
        self.send_later(after, Event::to::<Frontends>(event));
    }
}
