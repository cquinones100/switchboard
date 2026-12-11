//! What a tab's history reads from its Claude session's transcript: the
//! moments the timeline marks (your turns, commits, review rounds, the
//! answers you gave at questions, compactions), the context the session
//! used over time, and the conversation itself, each turn's prompt with
//! what Claude said and the tools it called in a few words (`Talk`), which
//! the history shows at the moment chosen and searches. New with UX 2.0's board 6, with no tmux-version file
//! behind it.
//!
//! The transcript is read through `agent::transcript`, off the server's
//! task and only as far as it has grown since the last read; a line this
//! doesn't recognise is passed over, so a change of shape loses a lane's
//! marks and nothing else.
//!
//! The context a reply used is its prompt's tokens (`input_tokens` and the
//! cache's two) over the model's window, which the transcript doesn't say:
//! the window is worked out from what the statusline last wrote for the
//! session (its used share against the last reply's tokens), else taken as
//! 200k tokens, or a million once a reply used more than that.

use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde_json::Value;

use crate::agent::transcript::{Entry, Kind, by_you, result_text, str_of};
use crate::sidebar::claude::tool_text;

/// A commit made in the session, by the `git commit` that made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub at: i64,
    /// Its short hash and subject, from git's `[branch abc1234] subject`;
    /// empty when the output didn't say.
    pub hash: String,
    pub subject: String,
}

/// A round of `switchboard codex-review`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round {
    pub at: i64,
    /// Its number in the session, from 1.
    pub number: usize,
    /// It found nothing, when its JSON came back in the call's result.
    pub clean: bool,
    /// How many findings its JSON listed; `None` until its result came, or
    /// when it held none.
    pub findings: Option<usize>,
}

/// One of your turns as the history shows it: your prompt, then what
/// Claude said and the tools it called, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Talk {
    pub at: i64,
    pub prompt: String,
    pub said: Vec<Said>,
}

/// A part of Claude's reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Text(String),
    /// A tool call in a few words (`Bash: cargo test`).
    Tool(String),
}

/// The most of one text kept: a turn is read for what it says, and a
/// pasted log shouldn't hold megabytes in the server.
const KEEP: usize = 8000;

fn kept(text: &str) -> String {
    match text.char_indices().nth(KEEP) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// A question asked with AskUserQuestion and what you chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// When it was asked, and when you answered.
    pub asked: i64,
    pub at: i64,
    pub chose: String,
}

/// A compaction, with the context before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compaction {
    pub at: i64,
    /// The prompt's tokens before it, as Claude Code recorded them.
    pub before: u64,
}

/// What the timeline marks, read from a transcript. Times are seconds
/// since the epoch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lanes {
    /// The transcript's first entry with a time: where the span starts,
    /// and its last, where an earlier session's ends.
    pub first: Option<i64>,
    pub last: Option<i64>,
    pub turns: Vec<i64>,
    pub commits: Vec<Commit>,
    pub rounds: Vec<Round>,
    pub answers: Vec<Answer>,
    pub compactions: Vec<Compaction>,
    /// Each reply's prompt tokens, as it came.
    pub context: Vec<(i64, u64)>,
    /// The conversation, a turn each, shared so a draw's copy of the lanes
    /// copies no text; only the last turn grows.
    pub talk: Vec<Arc<Talk>>,
    /// The calls not answered yet, by id: (tool, asked at, round number),
    /// for a result that comes in a later read.
    pending: Vec<(String, Pending)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pending {
    Commit,
    Round(usize),
    Ask(i64),
}

/// The window a session's context is measured against, in tokens.
pub const WINDOW: u64 = 200_000;
pub const LARGE_WINDOW: u64 = 1_000_000;

impl Lanes {
    /// The window: from the statusline's last `used` share against the
    /// last reply's tokens when it has one, else by the most a reply used.
    pub fn window(&self, used: Option<f64>) -> u64 {
        let last = self.context.last().map(|(_, t)| *t).unwrap_or(0);
        if let Some(used) = used.filter(|u| *u > 1.0)
            && last > 0
        {
            let implied = last as f64 * 100.0 / used;
            // The nearer of the two windows Claude models have.
            return if (implied - WINDOW as f64).abs() < (implied - LARGE_WINDOW as f64).abs() {
                WINDOW
            } else {
                LARGE_WINDOW
            };
        }
        if self.context.iter().any(|(_, t)| *t > WINDOW) {
            LARGE_WINDOW
        } else {
            WINDOW
        }
    }

    /// Takes in the lines of what the transcript has grown by.
    pub fn take(&mut self, line: &str) {
        if let Some(entry) = Entry::parse(line) {
            self.entry(&entry);
        }
    }

    fn entry(&mut self, entry: &Entry) {
        if entry.sidechain() {
            return;
        }
        let at = entry.seconds();
        if at == 0 {
            return;
        }
        self.first.get_or_insert(at);
        self.last = Some(self.last.map_or(at, |l| l.max(at)));
        if entry.meta() {
            return;
        }
        match entry.kind() {
            Kind::System if str_of(entry.get("subtype")) == "compact_boundary" => {
                let before = entry
                    .pointer("/compactMetadata/preTokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                self.compactions.push(Compaction { at, before });
            }
            // A message typed while Claude works is queued as an attachment
            // rather than a user entry: a turn of yours as well, unlike a
            // background task's notification queued the same way.
            Kind::Attachment
                if entry.pointer("/attachment/type").and_then(Value::as_str)
                    == Some("queued_command")
                    && by_you(entry.pointer("/attachment/origin/kind"))
                    && entry
                        .pointer("/attachment/commandMode")
                        .and_then(Value::as_str)
                        .is_none_or(|m| m == "prompt") =>
            {
                let prompt = str_of(entry.pointer("/attachment/prompt"));
                self.turn(at, prompt);
            }
            Kind::Assistant => self.reply(entry, at),
            Kind::User => self.user(entry, at),
            _ => {}
        }
    }

    fn reply(&mut self, entry: &Entry, at: i64) {
        if let Some(usage) = entry.pointer("/message/usage") {
            let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
            let tokens =
                n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens");
            // Each part of a message is an entry of its own, with the
            // message's usage again.
            if tokens > 0 && self.context.last() != Some(&(at, tokens)) {
                self.context.push((at, tokens));
            }
        }
        for part in entry.parts() {
            let said = match str_of(part.get("type")) {
                "text" => Some(Said::Text(kept(str_of(part.get("text")).trim()))),
                "tool_use" => Some(Said::Tool(kept(&tool_text(part)))),
                _ => None,
            };
            if let Some(said) = said.filter(|s| !matches!(s, Said::Text(t) if t.is_empty())) {
                if self.talk.is_empty() {
                    self.talk.push(Arc::new(Talk {
                        at,
                        prompt: String::new(),
                        said: Vec::new(),
                    }));
                }
                let last = self.talk.last_mut().expect("one is there");
                Arc::make_mut(last).said.push(said);
            }
        }
        for part in entry.parts_of("tool_use") {
            let id = str_of(part.get("id")).to_string();
            let name = str_of(part.get("name"));
            let command = part
                .pointer("/input/command")
                .and_then(Value::as_str)
                .unwrap_or("");
            let pending = if name == "AskUserQuestion" {
                Pending::Ask(at)
            } else if name == "Bash" && is_review(command) {
                let number = self.rounds.len() + 1;
                self.rounds.push(Round {
                    at,
                    number,
                    clean: false,
                    findings: None,
                });
                Pending::Round(number)
            } else if name == "Bash" && is_commit(command) {
                Pending::Commit
            } else {
                continue;
            };
            self.pending.push((id, pending));
        }
    }

    fn user(&mut self, entry: &Entry, at: i64) {
        let results: Vec<&Value> = entry.parts_of("tool_result").collect();
        if results.is_empty() {
            if by_you(entry.pointer("/origin/kind"))
                && let Some(prompt) = entry.prompt_text()
            {
                self.turn(at, &prompt);
            }
            return;
        }
        for result in results {
            let id = str_of(result.get("tool_use_id"));
            let Some(i) = self.pending.iter().position(|(p, _)| p == id) else {
                continue;
            };
            let (_, pending) = self.pending.remove(i);
            let failed = result.get("is_error") == Some(&Value::Bool(true));
            let text = result_text(result, "\n");
            match pending {
                // git's summary line says the commit was made, whatever came
                // after it in the same call (a push refused).
                Pending::Commit => {
                    if let Some((hash, subject)) = commit_line(&text) {
                        self.commits.push(Commit { at, hash, subject });
                    }
                }
                Pending::Round(number) => {
                    if let Some(round) = self.rounds.iter_mut().find(|r| r.number == number) {
                        round.findings = findings(&text).filter(|_| !failed);
                        round.clean = round.findings == Some(0);
                    }
                }
                Pending::Ask(asked) if !failed => {
                    let chose = answers(&text);
                    if !chose.is_empty() {
                        self.answers.push(Answer { asked, at, chose });
                    }
                }
                _ => {}
            }
        }
    }
}

impl Lanes {
    /// A turn of yours begins.
    fn turn(&mut self, at: i64, prompt: &str) {
        self.turns.push(at);
        self.talk.push(Arc::new(Talk {
            at,
            prompt: kept(prompt.trim()),
            said: Vec::new(),
        }));
    }

    /// The turn `at` falls in: the last begun by then, else the first.
    pub fn talk_at(&self, at: i64) -> Option<usize> {
        if self.talk.is_empty() {
            return None;
        }
        Some(self.talk.partition_point(|t| t.at <= at).saturating_sub(1))
    }

    /// The turns whose prompt or reply holds `words`, case aside.
    pub fn find(&self, words: &str) -> Vec<usize> {
        let words = words.to_lowercase();
        if words.is_empty() {
            return Vec::new();
        }
        let holds = |t: &str| t.to_lowercase().contains(&words);
        self.talk
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                holds(&t.prompt)
                    || t.said.iter().any(|s| match s {
                        Said::Text(x) | Said::Tool(x) => holds(x),
                    })
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// A Bash command that runs `git commit`, git's own options before it or
/// not (`git -C dir commit`, `git -c key=value commit`), not one that only
/// mentions it.
pub fn is_commit(command: &str) -> bool {
    static COMMIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)(?:^|[;&|(]\s*)git(?:\s+-[^\s=]+(?:=\S+|\s+[^-\s]\S*)?)*\s+commit\b")
            .expect("a regex")
    });
    COMMIT.is_match(command)
}

/// A Bash command that runs a review round: `codex-review` run as a
/// command (`switchboard codex-review …`, or the link by its name), not one
/// that only mentions it, asks for its help or for a patch id.
fn is_review(command: &str) -> bool {
    static REVIEW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)(?:^|[;&|(]\s*)(?:\S*switchboard\s+)?codex-review\b").expect("a regex")
    });
    REVIEW.is_match(command)
        && !["--patch-id", "--help", " -h"]
            .iter()
            .any(|flag| command.contains(flag))
}

/// The hash and subject in git commit's first line, `[main abc1234] subject`.
fn commit_line(text: &str) -> Option<(String, String)> {
    static HASH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)^\[[^\]\n]*?\b([0-9a-f]{7,40})\][ \t]*(.*)$").expect("a regex")
    });
    HASH.captures(text)
        .map(|c| (c[1].to_string(), c[2].trim().to_string()))
}

/// How many findings a round's JSON lists.
fn findings(text: &str) -> Option<usize> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str::<Value>(text.get(start..=end)?)
        .ok()
        .and_then(|v| v.get("findings").and_then(Value::as_array).map(Vec::len))
}

/// What you chose at a question, from AskUserQuestion's result
/// (`User has answered your questions: "Q"="A", "Q2"="B". ...`).
fn answers(text: &str) -> String {
    static PAIR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""[^"]*"="([^"]*)""#).expect("a regex"));
    PAIR.captures_iter(text)
        .map(|c| c[1].to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn take(lanes: &mut Lanes, text: &str) {
        text.lines().for_each(|l| lanes.take(l));
    }

    fn line(v: Value) -> String {
        format!("{v}\n")
    }

    fn at(minute: u32) -> String {
        format!("2026-11-08T13:{minute:02}:00Z")
    }

    fn secs(minute: u32) -> i64 {
        at(minute).parse::<jiff::Timestamp>().unwrap().as_second()
    }

    fn bash(minute: u32, id: &str, command: &str, tokens: u64) -> String {
        line(json!({
            "type": "assistant", "timestamp": at(minute),
            "message": {
                "usage": {"input_tokens": 10, "cache_read_input_tokens": tokens - 10},
                "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]
            }
        }))
    }

    fn result(minute: u32, id: &str, text: &str) -> String {
        line(json!({
            "type": "user", "timestamp": at(minute),
            "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": text}]}
        }))
    }

    #[test]
    fn reads_turns_commits_rounds_and_answers() {
        let mut text = String::new();
        text += &line(
            json!({"type": "user", "timestamp": at(0), "message": {"content": "fix the bug"}}),
        );
        text += &bash(2, "c1", "git add -A && git commit -m 'Fix it'", 20_000);
        text += &result(3, "c1", "[main 3f2a91c] Fix it\n 1 file changed");
        text += &bash(4, "r1", "switchboard codex-review --notes n.md", 30_000);
        text += &result(
            9,
            "r1",
            r#"{"summary":"x","findings":[{"severity":"medium"}]}"#,
        );
        text += &bash(10, "r2", "switchboard codex-review --notes n.md", 40_000);
        text += &result(14, "r2", r#"{"summary":"x","findings":[]}"#);
        text += &line(json!({
            "type": "assistant", "timestamp": at(15),
            "message": {"content": [{"type": "tool_use", "id": "q1", "name": "AskUserQuestion", "input": {}}]}
        }));
        text += &result(
            21,
            "q1",
            r#"User has answered your questions: "Fix it?"="1. Fix it". You can now continue."#,
        );
        text += &bash(22, "e1", "echo git commit is not run here", 41_000);
        text += &line(
            json!({"type": "user", "timestamp": at(23), "isMeta": true, "message": {"content": "caveat"}}),
        );
        let mut lanes = Lanes::default();
        take(&mut lanes, &text);
        assert_eq!(lanes.first, Some(secs(0)));
        assert_eq!(lanes.turns, vec![secs(0)]);
        assert_eq!(
            lanes.commits,
            vec![Commit {
                at: secs(3),
                hash: "3f2a91c".into(),
                subject: "Fix it".into(),
            }]
        );
        assert_eq!(
            lanes.rounds,
            vec![
                Round {
                    at: secs(4),
                    number: 1,
                    clean: false,
                    findings: Some(1),
                },
                Round {
                    at: secs(10),
                    number: 2,
                    clean: true,
                    findings: Some(0),
                },
            ]
        );
        assert_eq!(
            lanes.answers,
            vec![Answer {
                asked: secs(15),
                at: secs(21),
                chose: "1. Fix it".into()
            }]
        );
        assert_eq!(
            lanes.context.iter().map(|(_, t)| *t).collect::<Vec<_>>(),
            vec![20_000, 30_000, 40_000, 41_000]
        );
    }

    #[test]
    fn keeps_each_turns_prompt_reply_and_calls_and_finds_words_in_them() {
        let mut text = String::new();
        text += &line(json!({
            "type": "assistant", "timestamp": at(0),
            "message": {"content": [{"type": "text", "text": "Ready."}]}
        }));
        text += &line(
            json!({"type": "user", "timestamp": at(1), "message": {"content": "Rename the Widget type"}}),
        );
        text += &line(json!({
            "type": "assistant", "timestamp": at(2),
            "message": {"content": [
                {"type": "text", "text": "Renaming it."},
                {"type": "tool_use", "id": "b1", "name": "Bash", "input": {"command": "cargo check\nmore"}}
            ]}
        }));
        text += &line(json!({
            "type": "assistant", "timestamp": at(3),
            "message": {"content": [{"type": "text", "text": "Done: it is Gadget now."}]}
        }));
        text += &line(
            json!({"type": "attachment", "timestamp": at(4), "attachment": {
            "type": "queued_command", "prompt": "and the docs"}}),
        );
        let mut lanes = Lanes::default();
        take(&mut lanes, &text);
        assert_eq!(lanes.talk.len(), 3, "what came before your first turn too");
        assert_eq!(lanes.talk[0].prompt, "");
        let turn = &lanes.talk[1];
        assert_eq!(
            (turn.at, turn.prompt.as_str()),
            (secs(1), "Rename the Widget type")
        );
        assert_eq!(
            turn.said,
            vec![
                Said::Text("Renaming it.".into()),
                Said::Tool("Bash: cargo check".into()),
                Said::Text("Done: it is Gadget now.".into()),
            ]
        );
        assert_eq!(lanes.talk[2].prompt, "and the docs");
        assert_eq!(lanes.last, Some(secs(4)));
        assert_eq!(lanes.talk_at(secs(2)), Some(1));
        assert_eq!(lanes.talk_at(secs(0) - 60), Some(0));
        assert_eq!(lanes.find("gadget"), vec![1]);
        assert_eq!(lanes.find("CARGO"), vec![1]);
        assert_eq!(lanes.find("docs"), vec![2]);
        assert!(lanes.find("").is_empty());
    }

    #[test]
    fn labels_a_commit_by_its_subject_and_a_round_by_its_findings() {
        assert_eq!(
            commit_line("[issue/5 3f2a91c] Fix the bug\n 1 file changed"),
            Some(("3f2a91c".into(), "Fix the bug".into()))
        );
        assert_eq!(findings(r#"{"findings":[{"a":1},{"b":2}]}"#), Some(2));
        assert_eq!(findings("no JSON"), None);
    }

    #[test]
    fn a_commit_with_gits_own_options_before_it_counts() {
        assert!(is_commit("git commit -m x"));
        assert!(is_commit("git -C /w commit -m x"));
        assert!(is_commit("git -c commit.gpgsign=false commit -m x"));
        assert!(is_commit("git --no-pager commit -m x"));
        assert!(is_commit("git add -A && git commit -m x"));
        assert!(!is_commit("echo git commit"));
        assert!(!is_commit("git log --grep commit"));
    }

    #[test]
    fn only_a_review_run_counts_as_a_round() {
        assert!(is_review("switchboard codex-review --notes n.md"));
        assert!(is_review("cd /w && switchboard codex-review --base x"));
        assert!(is_review("codex-review --notes n.md"));
        assert!(!is_review("rg -n codex-review src"));
        assert!(!is_review("switchboard codex-review --help"));
        assert!(!is_review("switchboard codex-review --patch-id a b"));
    }

    #[test]
    fn a_commit_counts_when_a_later_command_in_its_call_fails() {
        let mut lanes = Lanes::default();
        take(
            &mut lanes,
            &bash(2, "c1", "git commit -m x && git push", 1000),
        );
        take(
            &mut lanes,
            &line(json!({
                "type": "user", "timestamp": at(3),
                "message": {"content": [{"type": "tool_result", "tool_use_id": "c1", "is_error": true,
                    "content": "[main a1c3e52] x\nerror: failed to push"}]}
            })),
        );
        assert_eq!(lanes.commits.len(), 1);
    }

    #[test]
    fn a_message_typed_while_claude_works_is_a_turn() {
        let mut lanes = Lanes::default();
        take(
            &mut lanes,
            &line(
                json!({"type": "attachment", "timestamp": at(5), "attachment": {
            "type": "queued_command", "commandMode": "prompt", "prompt": "also do x"}}),
            ),
        );
        take(
            &mut lanes,
            &line(
                json!({"type": "attachment", "timestamp": at(6), "attachment": {
            "type": "queued_command", "commandMode": "task-notification", "prompt": "<task-notification/>"}}),
            ),
        );
        take(
            &mut lanes,
            &line(
                json!({"type": "attachment", "timestamp": at(7), "attachment": {
            "type": "queued_command", "prompt": "and y"}}),
            ),
        );
        take(
            &mut lanes,
            &line(
                json!({"type": "user", "timestamp": at(8), "origin": {"kind": "peer"},
            "message": {"content": "An agent reported back"}}),
            ),
        );
        assert_eq!(lanes.turns, vec![secs(5), secs(7)]);
    }

    #[test]
    fn a_result_in_a_later_read_finds_its_call() {
        let mut lanes = Lanes::default();
        take(&mut lanes, &bash(2, "c1", "git -C /w commit -m x", 1000));
        take(&mut lanes, &result(3, "c1", "[b a1c3e52] x"));
        assert_eq!(lanes.commits.len(), 1);
        assert_eq!(lanes.commits[0].hash, "a1c3e52");
    }

    #[test]
    fn a_compaction_is_marked_with_the_context_before_it() {
        let mut lanes = Lanes::default();
        take(
            &mut lanes,
            &line(json!({
                "type": "system", "subtype": "compact_boundary", "timestamp": at(30),
                "compactMetadata": {"trigger": "auto", "preTokens": 132_000}
            })),
        );
        assert_eq!(
            lanes.compactions,
            vec![Compaction {
                at: secs(30),
                before: 132_000
            }]
        );
    }

    #[test]
    fn the_window_follows_the_statusline_else_the_largest_reply() {
        let mut lanes = Lanes {
            context: vec![(1, 100_000)],
            ..Lanes::default()
        };
        assert_eq!(lanes.window(None), WINDOW);
        assert_eq!(lanes.window(Some(50.0)), WINDOW);
        assert_eq!(lanes.window(Some(10.0)), LARGE_WINDOW);
        lanes.context.push((2, 300_000));
        assert_eq!(lanes.window(None), LARGE_WINDOW);
    }
}
