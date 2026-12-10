//! The standalone diff's question before it looks for a story's habits:
//! `switchboard-diff`, and `switchboard diff` run outside the workspace,
//! which has no trusted-dirs to decide by, as the workspace decides
//! through `habits::may_look`. Once a story is told, while the story is on,
//! it asks in the diff's own box what habits are and whether the
//! repository is code you trust: "Yes, this once" looks, "Always for this
//! repository" keeps the repository in the diff's own list
//! (`crate::trusted`) and looks, now and from then on without asking, and
//! "No" looks for nothing. A branch with someone else's commits is never
//! asked about, looked in or kept, and its habits say why.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};
use switchboard_ui::{Menu, MenuOption};

use super::own::Choice;
use super::{Act, App, Msg};
use crate::habits::{self, Asked, Habits, Look};
use crate::{trusted, util};

/// An answer to the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Said {
    Once,
    Always,
    No,
}

/// The question's options, in its order, and what each answers.
const OPTIONS: &[(&str, Said)] = &[
    ("Yes, this once", Said::Once),
    ("Always for this repository", Said::Always),
    ("No", Said::No),
];

/// Whether the branch at `top` may be asked about: where Switchboard
/// answers for the diff (`switchboard diff` outside the workspace), its
/// own check (`src/trust.rs`, trusted-dirs honored); for `switchboard-diff`,
/// which nothing answers, the diff's mirror of it (`trusted::branch_yours`).
fn branch_yours(top: &std::path::Path) -> Result<(), String> {
    use switchboard_plugin_api::{Action, Answer, ask};
    let answer = crate::host::host().ask(Action::Code(ask::Code::Trusted { dir: top.into() }));
    match answer {
        Answer::Flag { on: true } => Ok(()),
        // Switchboard says only no, so the diff's mirror says why, or
        // that Switchboard's own check said no where the mirror finds none.
        Answer::Flag { on: false } => trusted::branch_yours(top).and(Err(trusted::REFUSED.into())),
        _ => trusted::branch_yours(top),
    }
}

/// How long the question takes no keys once it opens.
const SETTLING: Duration = Duration::from_millis(800);

/// What the habits say after a No.
pub(super) const SAID_NO: &str = "you said no";

impl App {
    /// Whether this is the standalone diff, which asks before it looks:
    /// `switchboard-diff`, or `switchboard diff` with no workspace around it.
    pub(super) fn standalone(&self) -> bool {
        crate::host::is_alone() || !self.opts.server
    }

    /// The standalone diff's look at `asked`, decided off the screen's
    /// thread, since whose branch it is takes git: the habits kept, or a
    /// look another program has under way, followed without asking, since
    /// neither sends anything; else none on a branch with someone else's
    /// commits, a look in a repository answered "Always", and the question
    /// for any other (`decided`).
    pub(super) fn decide_alone(&mut self, asked: Asked) {
        // A story with no chapter told has nothing to look for, as
        // `Looker::find` has it, so nothing to ask about.
        if asked.told.told() == 0 {
            return;
        }
        let (tx, id) = (self.tx.clone(), self.tells);
        std::thread::spawn(move || {
            let have = habits::kept(&asked.key, &asked.head).is_some()
                || habits::is_looking(&asked.key, &asked.head);
            let verdict = if have {
                Ok(true)
            } else {
                branch_yours(&asked.top).map(|()| trusted::listed(&asked.top))
            };
            let _ = tx.send(Msg::Decided(id, Box::new(asked), verdict));
        });
    }

    /// What `decide_alone` found of the story by `id`: why there is no
    /// look, a look, or the question. One of a story since told again is
    /// dropped, its own decided in its place.
    pub(super) fn decided(&mut self, id: u64, mut asked: Asked, verdict: Result<bool, String>) {
        if id != self.tells || !self.opts.story {
            return;
        }
        match verdict {
            Err(why) => self.habits_said(Look::Skipped(why)),
            Ok(true) => {
                asked.yes = true;
                self.look_for_habits(asked);
            }
            Ok(false) => self.asking = Some((id, asked)),
        }
    }

    /// The question opened while one waits and nothing else is in front:
    /// no other box, the settings view or a commit of the history, which
    /// it waits for to close, or a line being typed. One of a story since
    /// told again, or with the
    /// story turned off since, is forgotten. Whether it opened.
    pub(super) fn ask_again(&mut self) -> bool {
        let stale = self
            .asking
            .as_ref()
            .is_some_and(|(id, _)| *id != self.tells);
        if stale || !self.opts.story {
            self.asking = None;
            // An open one too, whose answer would be dropped.
            if self.menu.as_ref().is_some_and(|m| m.asks_habits()) {
                self.menu = None;
            }
            return false;
        }
        let Some((_, asked)) = &self.asking else {
            return false;
        };
        // Nor while something is being typed (a search, the list's
        // filter, a key's second half), whose keys it would take.
        let typing = self.prompt.is_some() || self.filtering || self.pending.is_some();
        if self.menu.is_some() || self.settings.is_some() || self.history.is_some() || typing {
            return false;
        }
        let repo = util::tilde(&asked.top);
        let body = format!(
            "After telling the story, Claude can read the rest of {repo} to find what an AI-written change tends to get wrong: code that repeats code already there, a much shorter way to the same result, a feature done differently from a similar one. It reads the repository's files with Read, Grep and Glob, and nothing outside it. Is {repo} code you trust?"
        );
        let options = OPTIONS.iter().map(|(l, _)| MenuOption::new(*l)).collect();
        // No is chosen as it opens, so Enter is No: an exception to Enter
        // being yes, since yes sends the repository's files to Claude,
        // which an Enter pressed to read on shouldn't do. Esc, a click
        // outside and a closed input are No as well (`close_menu`). Its
        // options have no keys, and a digit takes none of them, so a count
        // typed to read on (`2j`) doesn't answer it.
        let no = OPTIONS.len() - 1;
        let menu = Menu::new("Look for habits?", options)
            .body(body)
            .at(no)
            .keys_first();
        let choices = OPTIONS.iter().map(|(_, s)| Choice::Habits(*s)).collect();
        self.open_box(menu, choices);
        self.question_opened = Some(Instant::now());
        self.question_at = no;
        true
    }

    /// A key to the question: `/` opens no search in it, since a search
    /// chooses its first match, Yes. An option the pointer lit and keys
    /// didn't choose is let go for No before the key moves or takes, so
    /// Enter never takes a yes that only the pointer rested on, and
    /// otherwise takes what is drawn as chosen. None where the question
    /// isn't up.
    pub(super) fn question_key(&mut self, key: KeyEvent) -> Option<Act> {
        let open = self.menu.as_mut().filter(|m| m.asks_habits())?;
        if key.code == KeyCode::Char('/') {
            return Some(Act::Same);
        }
        if open.menu.cursor() != self.question_at {
            let no = OPTIONS.len() - 1;
            let menu = std::mem::replace(&mut open.menu, Menu::new("", Vec::new()));
            open.menu = menu.at(no);
        }
        let act = self.menu_key(key);
        if let Some(open) = self.menu.as_ref().filter(|m| m.asks_habits()) {
            self.question_at = open.menu.cursor();
        }
        Some(act)
    }

    /// Whether the question opened too short a while ago to be answered
    /// by a key: it opens on its own while the story is read, so a key
    /// pressed to read on (j and Enter, gg) is meant for the story, not
    /// for moving onto Yes and taking it.
    pub(super) fn question_settling(&self) -> bool {
        self.menu.as_ref().is_some_and(|m| m.asks_habits())
            && self
                .question_opened
                .is_some_and(|at| at.elapsed() < SETTLING)
    }

    /// The question answered: looked for this once, kept and looked for,
    /// or not. One asked of a story since told again is dropped, its own
    /// question asked in its place.
    pub(super) fn answer_habits(&mut self, said: Said) {
        let Some((tells, mut asked)) = self.asking.take() else {
            return;
        };
        if tells != self.tells {
            return;
        }
        match said {
            Said::No => {
                self.habits_said(Look::Skipped(SAID_NO.into()));
                return;
            }
            Said::Always => {
                if let Err(why) = trusted::keep(&asked.top) {
                    self.say(why);
                }
            }
            Said::Once => {}
        }
        asked.yes = true;
        self.look_for_habits(asked);
    }

    /// The box up closed with no choice taken: the question's a No.
    pub(super) fn close_menu(&mut self) {
        if self.menu.take().is_some_and(|open| open.asks_habits()) {
            self.answer_habits(Said::No);
        }
    }

    /// Where the habits stand, said as a look would say it.
    fn habits_said(&mut self, look: Look) {
        let _ = self.tx.send(Msg::Habits(self.tells, Habits::at(look)));
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{Receiver, channel};

    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::super::Options;
    use super::super::tests::{STORY_ANSWER, opts, screen, story_app_told};
    use super::*;

    fn git_in(top: &Path, args: &[&str]) {
        let ok = switchboard_plugin_api::sdk::git_command(top)
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    /// A repository on a branch of your own commits beyond main.
    fn repository(name: &str) -> PathBuf {
        let top = std::env::temp_dir().join(format!("diff-question-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(&top).unwrap();
        git_in(&top, &["init", "-q", "-b", "main"]);
        git_in(&top, &["config", "user.name", "Me"]);
        git_in(&top, &["config", "user.email", "me@example.com"]);
        git_in(&top, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git_in(&top, &["checkout", "-q", "-b", "work"]);
        git_in(&top, &["commit", "-q", "--allow-empty", "-m", "mine"]);
        top
    }

    /// The story app, its story told of the change in `top` in the diff
    /// alone, with what it says of the habits heard.
    fn told_in(top: &Path) -> (App, std::sync::mpsc::Receiver<Msg>) {
        let mut app = story_app_told(
            Options {
                haiku: true,
                ..opts()
            },
            STORY_ANSWER,
        );
        let (tx, rx) = channel();
        app.tx = tx;
        app.change.as_mut().unwrap().top = top.to_path_buf();
        app.looks.clear();
        app.asking = None;
        app.menu = None;
        ask(&mut app, &rx);
        (app, rx)
    }

    /// The habits asked for, and what was decided of them taken in.
    fn ask(app: &mut App, rx: &Receiver<Msg>) {
        app.ask_habits();
        // What was said before it is passed over.
        loop {
            let msg = rx.recv_timeout(Duration::from_secs(30)).expect("decided");
            if let Msg::Decided(..) = msg {
                app.event(msg);
                // Answered as if after a while.
                app.question_opened = None;
                return;
            }
        }
    }

    fn key(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    /// What the habits were last said to be.
    fn said(rx: &std::sync::mpsc::Receiver<Msg>) -> Option<Look> {
        rx.try_iter()
            .filter_map(|m| match m {
                Msg::Habits(_, habits) => Some(habits.look),
                _ => None,
            })
            .last()
    }

    #[test]
    fn the_question_says_what_habits_are_and_enter_and_esc_are_no() {
        let top = repository("no");
        let (mut app, rx) = told_in(&top);
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains("Look for habits?"), "{shown}");
        assert!(shown.contains("repeats code already there"), "{shown}");
        assert!(shown.contains("Read, Grep and Glob"), "{shown}");
        assert!(shown.contains("› No"), "No is chosen as it opens: {shown}");
        // A key pressed as it opens is taken by nothing.
        app.question_opened = Some(Instant::now());
        key(&mut app, KeyCode::Up);
        key(&mut app, KeyCode::Enter);
        assert!(app.menu.as_ref().is_some_and(|m| m.asks_habits()));
        assert!(app.looks.is_empty());
        app.question_opened = None;
        // Nor does a search typed into it, which would choose Yes.
        for c in ['/', 'y', 'e', 's'] {
            key(&mut app, KeyCode::Char(c));
        }
        assert!(app.menu.as_ref().is_some_and(|m| m.asks_habits()));
        // Nor a hover onto Yes, which Enter doesn't take.
        if let Some(open) = app.menu.as_mut() {
            open.menu = std::mem::replace(&mut open.menu, Menu::new("", Vec::new())).at(0);
        }
        key(&mut app, KeyCode::Enter);
        assert!(app.menu.is_none() && app.looks.is_empty());
        assert_eq!(said(&rx), Some(Look::Skipped(SAID_NO.into())));
        ask(&mut app, &rx);
        // A digit typed to read on answers nothing.
        key(&mut app, KeyCode::Char('2'));
        assert!(app.menu.as_ref().is_some_and(|m| m.asks_habits()));
        assert!(!trusted::listed(&top));

        key(&mut app, KeyCode::Enter);
        assert!(app.menu.is_none() && app.asking.is_none());
        assert!(app.looks.is_empty(), "nothing looked for");
        assert_eq!(said(&rx), Some(Look::Skipped(SAID_NO.into())));
        assert!(!trusted::listed(&top));

        // Asked again of the next story, Esc closing it is a No too.
        ask(&mut app, &rx);
        assert!(app.menu.as_ref().is_some_and(|m| m.asks_habits()));
        key(&mut app, KeyCode::Esc);
        assert!(app.menu.is_none() && app.looks.is_empty());
        assert_eq!(said(&rx), Some(Look::Skipped(SAID_NO.into())));

        // So is M-m opening the settings view over it, alone.
        app.opts.alone = true;
        ask(&mut app, &rx);
        assert!(app.menu.as_ref().is_some_and(|m| m.asks_habits()));
        app.key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT));
        assert!(app.in_settings() && app.menu.is_none() && app.asking.is_none());
        assert_eq!(said(&rx), Some(Look::Skipped(SAID_NO.into())));
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn yes_this_once_looks_and_keeps_nothing() {
        let top = repository("once");
        let (mut app, rx) = told_in(&top);
        key(&mut app, KeyCode::Up);
        key(&mut app, KeyCode::Up);
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.looks.len(), 1);
        assert!(app.looks[0].yes);
        assert!(!trusted::listed(&top));
        // The next story is asked about again.
        ask(&mut app, &rx);
        assert!(app.menu.as_ref().is_some_and(|m| m.asks_habits()));
        // A story told anew (a commit read while the question is up)
        // closes the question of the one before.
        app.tells += 1;
        app.ask_again();
        assert!(app.menu.is_none() && app.asking.is_none());
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn always_keeps_the_repository_and_looks_from_then_on_without_asking() {
        let top = repository("always");
        let (mut app, rx) = told_in(&top);
        key(&mut app, KeyCode::Up);
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.looks.len(), 1);
        assert!(trusted::listed(&top));

        ask(&mut app, &rx);
        assert!(app.menu.is_none(), "not asked again");
        assert_eq!(app.looks.len(), 2);
        assert!(app.looks[1].yes);
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn a_branch_with_someone_elses_commits_is_neither_asked_about_looked_in_nor_kept() {
        let top = repository("others");
        git_in(
            &top,
            &[
                "-c",
                "user.email=alex@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "theirs",
            ],
        );
        let (mut app, rx) = told_in(&top);
        assert!(app.menu.is_none() && app.asking.is_none());
        assert!(app.looks.is_empty());
        assert!(!trusted::listed(&top));
        let look = said(&rx).unwrap();
        assert_eq!(look, Look::Skipped(trusted::OTHERS.into()));
        let mut placed = app.told.clone().unwrap();
        placed.habits = Habits::at(look);
        assert_eq!(
            habits::case_words(&placed).as_deref(),
            Some("Not looked for: the branch has someone else's commits.")
        );
        // Even once answered "Always", while the branch is that way.
        trusted::keep(&top).unwrap();
        ask(&mut app, &rx);
        assert!(app.menu.is_none() && app.looks.is_empty());
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn in_the_workspace_nothing_is_asked() {
        let top = repository("workspace");
        let mut app = story_app_told(
            Options {
                haiku: true,
                server: true,
                ..opts()
            },
            STORY_ANSWER,
        );
        app.change.as_mut().unwrap().top = top.clone();
        app.looks.clear();
        app.ask_habits();
        assert!(app.menu.is_none() && app.asking.is_none());
        assert_eq!(app.looks.len(), 1);
        assert!(!app.looks[0].yes, "the workspace decides through may_look");
        let _ = std::fs::remove_dir_all(&top);
    }
}
