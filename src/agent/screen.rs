//! The one reading of Claude Code's screen, which everything that answers
//! or watches a Claude tab shares: mission control's answer box, the Slack
//! relay, the phone app and the server's own checks. It reads the question
//! or permission prompt a tab shows (`options_in`, the relay's
//! lib/slack-relay/tabs.js `optionsIn`) and what pressing an answer there
//! takes (`answer_for`, `answer_said`, `presses`, tabs.js's `answerFor`,
//! `answerSaid` and `answerPrompt`), a draft left unsent in the prompt box
//! (`draft_in`), a dialog Claude Code shows before its session starts
//! (`dialog_in`), and a prompt's id, the hash of its question and options a
//! button or card carries so a tap answers only the prompt it was made for.
//! Anything typed into Claude's prompt gets `i` first while the screen
//! shows the prompt in vim's Normal mode (`into_prompt`,
//! tmux/claude-pane.sh's `claude_type` and lib/sidebar/tmux.js's
//! `typeIntoClaude`). Plain functions of the screen's text, moved here from
//! mission control's answer box and the remote front-ends' own module.

use std::sync::LazyLock;

use ratatui::text::Span;
use regex::Regex;

use crate::mux::input::{Key, KeyCode, Mods};

/// How long a paste is given to land before Enter follows it: sent at once,
/// Enter can reach Claude Code before it has taken the paste in, and be
/// lost (tabs.js's `PASTE_SETTLE_MS`).
pub const PASTE_SETTLE_MS: u64 = 300;

static OPTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:[❯›>]\s*)?(\d{1,2})[.)]\s+(.*\S)\s*$").expect("a regex"));
static CHECKBOX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[([ ✔✓xX])\]\s+(.*)$").expect("a regex"));
/// The row under a question of several answers that moves on: Submit, or,
/// in Claude Code 2.1.341 before a later question, Next.
static SUBMIT_ROW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:❯\s*)?(?:Submit|Next)$").expect("a regex"));
static RULE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\s\x{2500}-\x{257F}—-]+$").expect("a regex"));
/// The line Claude Code draws over a prompt, or its box's top: box-drawing
/// from the first column, where a command, set in under its title, draws
/// none of its own.
static TOP_RULE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\x{2500}-\x{257F}][\s\x{2500}-\x{257F}]*$").expect("a regex"));
/// The start of a line of the transcript (Claude's words, a tool's output,
/// what you typed), further out than a prompt's command is set in; ● only at
/// the margin, since a review of answers lists each with one.
static TRANSCRIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:●|\s{0,2}[⏺⎿✻❯])").expect("a regex"));
static QUESTION_TABS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[☐☒]").expect("a regex"));
/// Claude Code 2.1.341's line of a question's name, `Ask · Colors`, or of
/// several, `Ask  Colors ✔   Size   Submit`, each answered one with ✔
/// after it.
static ASK_NAMES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*Ask(?: · |\s{2,})(\S.*)$").expect("a regex"));
/// A line of Claude Code 2.1.341's review on Submit's step: a question's
/// name, a colon, and its answer, or `Not answered`.
static REVIEW_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s*)(\S[^:]*):\s{2,}(\S.*)$").expect("a regex"));
/// Claude Code's footer under a prompt or a dialog it draws, a line of
/// its own made of its hints set apart by `·` (each a key, then "to" and
/// what it does in a word or a few: `← to go back`), at least one of
/// them, in any place, one of the four in `known`, in either case (2.1.341
/// writes them in lower case, and 2.1.355 starts a permission prompt's
/// with `tab to amend`), which a numbered list in Claude's own reply never
/// has.
static FOOTER: LazyLock<Regex> = LazyLock::new(|| {
    let known = "(?i:Enter to select|Enter to confirm|Esc to cancel|↑/↓ to navigate)";
    let hint = r"[^\s·.]+(?:\s[^\s·.]+){0,2}\sto\s\w+(?:\s\w+){0,2}";
    Regex::new(&format!(
        r"^\s*(?:{hint}\s+·\s+)*{known}(?:\s+·\s+{hint})*$"
    ))
    .expect("a regex")
});
/// The title of an MCP server's input prompt (an elicitation).
static ELICITATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^MCP server "[^"]*" requests your input$"#).expect("a regex"));
/// An elicitation's two choices, side by side, the ❯ before the chosen
/// one, as the line right above its footer.
static ACCEPT_DECLINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:❯\s*Accept\s+Decline|Accept\s+(❯)\s*Decline)$").expect("a regex")
});
/// What a box's left edge is drawn with, on its rows top to bottom.
const BOX_EDGE: [char; 7] = ['│', '┃', '├', '┌', '└', '╭', '╰'];
static LABEL_TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}.*$").expect("a regex"));
static SCROLL_PILL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\S\s+·\s+\S+ to scroll$").expect("a regex"));

/// Whether Claude Code's fullscreen view (its `tui` setting) is scrolled
/// back: its screen then ends in a pill such as "Waiting for your answer ·
/// fn+↓ to scroll" over the transcript, and what Claude waits on, a
/// permission prompt or a question, is below what the screen holds.
pub fn scrolled_back(text: &str) -> bool {
    text.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .is_some_and(|l| SCROLL_PILL.is_match(l.trim_end()))
}

/// One numbered option of a prompt; `checked` for one that takes several
/// answers, ticked or not; `detail` the lines under its label (a question's
/// explainer of the choice, or the rest of a wrapped label), joined, empty
/// when it has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptOption {
    pub n: u32,
    pub label: String,
    pub checked: Option<bool>,
    pub detail: String,
}

/// Where the ❯ is in a question Claude asked: on an option, or on Submit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Option(u32),
    Submit,
}

/// A prompt a tab shows: its question, its options, whether it takes
/// several answers, the option whose label your own answer replaces, and
/// where the ❯ is (only for a question Claude asked, which has `free`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub question: String,
    /// Whether more may stand over `question` than was read of it, the rule
    /// drawn over the prompt being out of what was read.
    pub cut: bool,
    pub options: Vec<PromptOption>,
    pub multi: bool,
    /// Whether its options have a preview drawn in a box beside them, where
    /// a number only moves the ❯ and Enter chooses.
    pub preview: bool,
    pub free: Option<u32>,
    pub cursor: Option<Cursor>,
    /// The options whose screen shows more than their label: words cut
    /// from its end, or lines under it (a description, a wrapped label).
    pub more: Vec<u32>,
    /// The steps of a prompt of several questions, from the line of their
    /// names, Submit last; empty for a prompt of one question.
    pub steps: Vec<QuestionStep>,
    /// Which of `steps` is shown, read from the line's cells
    /// (`read_shown`), since its text loses the highlight that marks it;
    /// `None` when read from text alone.
    pub shown: Option<usize>,
    /// On Submit's step, Claude Code's review of the answers given.
    pub review: Vec<Reviewed>,
    /// Whether its options have no numbers, so choosing one moves the ❯
    /// to it with ↑ and ↓ and presses Enter (an MCP server's input prompt).
    pub arrows: bool,
}

/// One step of a prompt's questions: a question's name, as the line of
/// names shows it, and whether it is answered (☒, or 2.1.341's ✔ after
/// it), or Submit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionStep {
    pub name: String,
    pub answered: bool,
    pub submit: bool,
}

/// One question on Submit's step: the question, the answer given, `None`
/// for one left unanswered, and its step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewed {
    pub question: String,
    pub answer: Option<String>,
    pub step: Option<usize>,
}

/// Where to step in a prompt of several questions: back or forward, as ←
/// and → do, or to a step by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepTo {
    Back,
    Forward,
    Named(String),
}

impl StepTo {
    /// `back`, `forward`, or a step's name.
    pub fn parse(text: &str) -> StepTo {
        match text {
            "back" => StepTo::Back,
            "forward" => StepTo::Forward,
            name => StepTo::Named(name.to_string()),
        }
    }
}

/// Whether a line is the line of a prompt's questions' names: 2.1.335's
/// marks (`← ☐ Colors  ✔ Submit →`) or 2.1.341's `Ask` line.
fn names_line(line: &str) -> bool {
    QUESTION_TABS.is_match(line) || ASK_NAMES.is_match(line.trim_end())
}

/// The steps on the line of a prompt's questions' names. Claude Code
/// 2.1.335 marks each name, ☐ or ☒ answered, Submit ✔ last (`← ☐ Colors
/// ☒ Size  ✔ Submit →`), with one question or more; 2.1.341 draws
/// `Ask`, then the names set apart by spaces, each answered one with ✔
/// after it, Submit last (`Ask  Colors ✔   Size   Submit`), or, for one
/// question, `Ask · Colors`, read as that question and Submit, since a
/// question of several answers ends on a Submit step there too. Only a
/// line ending in Submit has steps.
fn steps_in(line: &str) -> Vec<QuestionStep> {
    let steps = match ASK_NAMES.captures(line.trim_end()) {
        Some(m) if !QUESTION_TABS.is_match(line) => ask_steps(&m[1]),
        _ => marked_steps(line),
    };
    let questions = steps.iter().filter(|s| !s.submit).count();
    let ends_in_submit = steps.last().is_some_and(|s| s.submit) && questions == steps.len() - 1;
    if ends_in_submit && questions >= 1 {
        steps
    } else {
        Vec::new()
    }
}

/// 2.1.335's line of names, each after its mark.
fn marked_steps(line: &str) -> Vec<QuestionStep> {
    const MARKS: [char; 3] = ['☐', '☒', '✔'];
    let chars: Vec<char> = line.chars().collect();
    let at: Vec<usize> = (0..chars.len())
        .filter(|&i| MARKS.contains(&chars[i]))
        .collect();
    at.iter()
        .enumerate()
        .map(|(k, &i)| {
            let end = at.get(k + 1).copied().unwrap_or(chars.len());
            let name: String = chars[i + 1..end].iter().collect();
            let name = name.trim().trim_end_matches('→').trim().to_string();
            QuestionStep {
                submit: chars[i] == '✔',
                answered: chars[i] == '☒',
                name,
            }
        })
        .collect()
}

/// 2.1.341's line of names, past its `Ask`.
fn ask_steps(names: &str) -> Vec<QuestionStep> {
    let step = |cell: &str| {
        let cell = cell.trim();
        let name = cell.trim_end_matches('✔').trim_end();
        QuestionStep {
            name: name.to_string(),
            answered: name.len() < cell.len(),
            submit: false,
        }
    };
    static GAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").expect("a regex"));
    let mut steps: Vec<QuestionStep> = GAP.split(names.trim()).map(step).collect();
    let several = steps.len() > 1;
    match steps.last_mut() {
        Some(last) if several && last.name == "Submit" && !last.answered => {
            last.submit = true;
        }
        _ if !several => steps.push(QuestionStep {
            name: "Submit".into(),
            answered: false,
            submit: true,
        }),
        _ => {}
    }
    steps
}

/// Claude Code's review of the answers on Submit's step, one for each of
/// the questions in `steps`, in their order. 2.1.335 lists under "Review
/// your answers" each answered question, then `→` and its answer, a line
/// set in past the arrow more of the answer, matched to the answered
/// steps in order, an unanswered step getting no answer. 2.1.341 lists
/// every question by its name, `Colors:  Blue`, `Not answered` for one
/// left unanswered, a line set in past the name more of the answer.
fn review_in(lines: &[&str], steps: &[QuestionStep]) -> Vec<Reviewed> {
    let mut out = match lines.iter().position(|l| l.trim() == "Review your answers") {
        Some(title) => arrow_review(&lines[title + 1..], steps),
        None => named_review(lines, steps),
    };
    out.sort_by_key(|r| r.step.unwrap_or(usize::MAX));
    out
}

/// 2.1.335's review, past its title.
fn arrow_review(lines: &[&str], steps: &[QuestionStep]) -> Vec<Reviewed> {
    let indent = |l: &str| l.chars().take_while(|c| c.is_whitespace()).count();
    let mut out: Vec<Reviewed> = Vec::new();
    let mut question: Vec<&str> = Vec::new();
    let mut arrow_at: Option<usize> = None;
    for l in lines {
        let t = l.trim();
        if let Some(answer) = t.strip_prefix('→') {
            arrow_at = Some(indent(l));
            out.push(Reviewed {
                question: question.join(" "),
                answer: Some(answer.trim().to_string()),
                step: None,
            });
            question.clear();
        } else if let (
            Some(at),
            true,
            Some(Reviewed {
                answer: Some(answer),
                ..
            }),
        ) = (arrow_at, question.is_empty(), out.last_mut())
            && indent(l) > at
        {
            answer.push(' ');
            answer.push_str(t);
        } else if t.starts_with('⚠') || t == "Some questions are unanswered" {
            continue;
        } else {
            arrow_at = None;
            question.push(t.trim_start_matches(['●', '•', '·', '-']).trim());
        }
    }
    let answered: Vec<usize> = (0..steps.len())
        .filter(|&i| steps[i].answered && !steps[i].submit)
        .collect();
    if answered.len() == out.len() {
        for (r, &step) in out.iter_mut().zip(&answered) {
            r.step = Some(step);
        }
        let unanswered = (0..steps.len()).filter(|&i| !steps[i].answered && !steps[i].submit);
        out.extend(unanswered.map(|i| Reviewed {
            question: steps[i].name.clone(),
            answer: None,
            step: Some(i),
        }));
    }
    out
}

/// 2.1.341's review: a line a question.
fn named_review(lines: &[&str], steps: &[QuestionStep]) -> Vec<Reviewed> {
    let indent = |l: &str| l.chars().take_while(|c| c.is_whitespace()).count();
    let mut out: Vec<Reviewed> = Vec::new();
    let mut name_at: Option<usize> = None;
    for l in lines {
        if let Some(m) = REVIEW_LINE.captures(l) {
            let name = m[2].trim().to_string();
            let answer = m[3].trim();
            name_at = Some(m[1].len());
            out.push(Reviewed {
                step: steps.iter().position(|s| !s.submit && s.name == name),
                question: name,
                answer: (answer != "Not answered").then(|| answer.to_string()),
            });
        } else if let (
            Some(at),
            Some(Reviewed {
                answer: Some(answer),
                ..
            }),
        ) = (name_at, out.last_mut())
            && indent(l) > at
        {
            answer.push(' ');
            answer.push_str(l.trim());
        } else {
            name_at = None;
        }
    }
    out
}

/// Which step the line of names shows, given the screen's rows as drawn:
/// Claude Code draws the one shown on a background of its own, or reversed,
/// which the text loses. The last row with the names is read.
pub fn read_shown(found: &mut Prompt, rows: &[Vec<Span<'_>>]) {
    if found.steps.is_empty() {
        return;
    }
    let Some(row) = rows.iter().rev().find(|r| {
        let text: String = r.iter().map(|s| s.content.as_ref()).collect();
        names_line(&text) && !steps_in(&text).is_empty()
    }) else {
        return;
    };
    let mut lit: Vec<String> = Vec::new();
    let mut joined = false;
    for span in row {
        let on = span
            .style
            .bg
            .is_some_and(|bg| bg != ratatui::style::Color::Reset)
            || span
                .style
                .add_modifier
                .contains(ratatui::style::Modifier::REVERSED);
        match (on, joined, lit.last_mut()) {
            (true, true, Some(last)) => last.push_str(&span.content),
            (true, _, _) => lit.push(span.content.to_string()),
            _ => {}
        }
        joined = on;
    }
    // Where no cell is lit (2.1.341's line of one question), what the text
    // told stays.
    let read = lit.iter().find_map(|text| {
        let name = text
            .trim()
            .trim_start_matches(['☐', '☒', '✔'])
            .trim_end_matches('✔')
            .trim();
        (!name.is_empty())
            .then(|| found.steps.iter().position(|s| s.name == name))
            .flatten()
    });
    if read.is_some() {
        found.shown = read;
    }
}

/// What stepping takes in a prompt of several questions: ← back, → forward,
/// or as many of either as a named step lies from the one shown.
pub fn step_presses(found: &Prompt, to: &StepTo) -> Result<(Vec<Press>, String), String> {
    if found.steps.is_empty() {
        return Err("its prompt has no steps".into());
    }
    let last = found.steps.len() - 1;
    let target = match (to, found.shown) {
        (StepTo::Back, Some(0)) => return Err("it already shows the first step".into()),
        (StepTo::Forward, Some(at)) if at == last => {
            return Err("it already shows the last step".into());
        }
        (StepTo::Back, Some(at)) => at - 1,
        (StepTo::Forward, Some(at)) => at + 1,
        // Unread, a step could press past either end, where Claude Code
        // takes the key as nothing and the phone waits on a change.
        (_, None) => return Err("which step it shows can't be read".into()),
        (StepTo::Named(name), Some(_)) => found
            .steps
            .iter()
            .position(|s| &s.name == name)
            .ok_or_else(|| format!("\"{name}\" isn't one of its steps"))?,
    };
    let at = found.shown.unwrap_or(0);
    if target == at {
        return Err(format!("it already shows {}", found.steps[at].name));
    }
    let code = if target > at {
        KeyCode::Right
    } else {
        KeyCode::Left
    };
    // In the free option's field (an answer of your own typed into a
    // question of several answers leaves the ❯ there), ← and → move the
    // text's cursor, so ↑ leaves the field first, keeping what was typed.
    let in_field = found.free.is_some() && found.cursor == found.free.map(Cursor::Option);
    let leave = in_field.then(|| Press::Key(Key::new(KeyCode::Up, Mods::NONE)));
    let presses = leave
        .into_iter()
        .chain((0..target.abs_diff(at)).map(|_| Press::Key(Key::new(code, Mods::NONE))))
        .collect();
    Ok((presses, format!("Stepped to {}", found.steps[target].name)))
}

/// The numbered choices a waiting tab is showing (a permission prompt, or a
/// question Claude asked), or `None`. Read from the bottom of the screen:
/// the last run of lines numbered 1, 2, 3…, which may have description
/// lines between them, and what is above it as the question: every line
/// back to the rule drawn over the prompt, or, with none, the few nearest.
///
/// A question Claude asks with AskUserQuestion has more to it. Its options
/// end with "Type something", for an answer of your own, `free`: in
/// Claude Code 2.1.335 a rule sets "Chat about this" apart below, and the
/// last option above the rule is free; 2.1.341 draws neither, and its last
/// option, "Type something else", is. With several questions they come one
/// at a time, under a line of their names (2.1.335's marked ☐ or ☒,
/// 2.1.341's after `Ask`), read as `steps`, with Submit's step reviewing
/// the answers (`review`). A question that takes several answers
/// (`multi`) shows each option as [ ] or [✔], and a Submit (or Next) row
/// after the options moves on. The screens each version drew are kept in
/// `screens/claude-code-<version>/`, and every one is read in its tests. One whose options carry a preview draws
/// it in a box to their right (`preview`), its edge on the options' rows.
///
/// A screen scrolled back (`scrolled_back`) shows none: the numbered lines
/// on it are the transcript's, a question answered long ago, while the
/// prompt Claude waits on is out of sight below. A numbered list is a
/// prompt only with Claude Code's footer (`FOOTER`) under it, or the
/// bottom of the box it is drawn in, so a list in Claude's reply above a
/// prompt that can't be read is never taken for one. The one exception is
/// 2.1.335's Submit step, drawn with no footer: Submit answers and Cancel
/// under a line of names, as the screen's last lines.
///
/// An MCP server's input prompt (`elicitation_in`) has no numbers: its
/// Accept and Decline are read as options 1 and 2, chosen with the arrows.
pub fn options_in(text: &str) -> Option<Prompt> {
    if scrolled_back(text) {
        return None;
    }
    let raw: Vec<&str> = text.split('\n').collect();
    // A preview beside the options is a box whose top corner, the first of
    // a box on its row, has words to its left (a prompt drawn in a box of
    // its own has none); every row with the box's edge at that column is
    // read without the box, so nothing drawn in it (a numbered list, a
    // divider) passes for an option, a description or the rule.
    let beside: Option<usize> = raw.iter().rev().find_map(|l| {
        let chars: Vec<char> = l.chars().collect();
        let at = chars.iter().position(|c| BOX_EDGE.contains(c))?;
        let words_left = chars[..at].iter().any(|c| !c.is_whitespace());
        (['┌', '╭'].contains(&chars[at]) && words_left).then_some(at)
    });
    let edge_at = |l: &str, at: usize| l.chars().nth(at).is_some_and(|c| BOX_EDGE.contains(&c));
    let mapped: Vec<String> = raw
        .iter()
        .map(|l| match beside {
            Some(at) if edge_at(l, at) => l.chars().take(at).collect(),
            _ => l.to_string(),
        })
        .map(|l| l.replace(['│', '┃'], " ").trim_end().to_string())
        .collect();
    let kept: Vec<usize> = (0..mapped.len())
        .filter(|&i| !mapped[i].trim().is_empty() && (i == 0 || mapped[i] != mapped[i - 1]))
        .collect();
    let lines: Vec<&str> = kept.iter().map(|&i| mapped[i].as_str()).collect();
    if let Some(found) = elicitation_in(&lines) {
        return Some(found);
    }
    struct Found {
        n: u32,
        label: String,
        checked: Option<bool>,
        line: usize,
        marked: bool,
        cut: bool,
    }
    let mut options: Vec<Found> = Vec::new();
    let mut first: Option<usize> = None;
    for i in (0..lines.len()).rev() {
        let Some(m) = OPTION.captures(lines[i]) else {
            continue;
        };
        let n: u32 = m[1].parse().unwrap_or(0);
        if !options.iter().any(|o| o.n == n) {
            let cut = LABEL_TAIL.is_match(&m[2]);
            let label = LABEL_TAIL.replace(&m[2], "").to_string();
            let (label, checked) = match CHECKBOX.captures(&label) {
                Some(b) => (b[2].to_string(), Some(&b[1] != " ")),
                None => (label, None),
            };
            let marked = lines[i].trim_start().starts_with(['❯', '›', '>']);
            options.push(Found {
                n,
                label,
                checked,
                line: i,
                marked,
                cut,
            });
        }
        first = Some(i);
        if n == 1 {
            break;
        }
    }
    options.sort_by_key(|o| o.n);
    if options.len() < 2 || options.iter().enumerate().any(|(i, o)| o.n != i as u32 + 1) {
        return None;
    }
    let first = first?;
    let last = options.last()?.line;
    // A line between an option and the next is more of it; under the last,
    // only a line set in past its number is, the screen's hints below
    // starting further out.
    let number_at = |l: &str| l.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
    let indent = |l: &str| l.len() - l.trim_start().len();
    let under: Vec<Vec<&str>> = options
        .iter()
        .enumerate()
        .map(|(at, o)| match options.get(at + 1) {
            Some(next) => lines
                .get(o.line + 1..next.line)
                .unwrap_or_default()
                .iter()
                .filter(|l| !RULE.is_match(l) && !SUBMIT_ROW.is_match(l))
                .copied()
                .collect(),
            None => lines[o.line + 1..]
                .iter()
                .take_while(|l| {
                    indent(l) > number_at(lines[o.line])
                        && !FOOTER.is_match(l)
                        && !SUBMIT_ROW.is_match(l)
                })
                .copied()
                .collect(),
        })
        .collect();
    // Past the last option's own lines and a Submit row, Claude Code's
    // footer follows within a line or two, or, for options drawn in a box
    // with the ❯ on one (a table in a reply has none), the box's bottom.
    let boxed = options
        .iter()
        .all(|o| raw[kept[o.line]].trim_start().starts_with(['│', '┃']));
    let own = last + 1 + under.last().map_or(0, Vec::len);
    let past = (own..lines.len())
        .find(|&i| !SUBMIT_ROW.is_match(lines[i]))
        .unwrap_or(lines.len());
    let foot = (past..lines.len()).take(2).find(|&i| {
        let l = lines[i];
        FOOTER.is_match(l)
            || (boxed
                && options
                    .iter()
                    .any(|o| lines[o.line].trim_start().starts_with('❯'))
                && l.trim_start().starts_with(['╰', '└']))
    });
    // Claude's prompt box drawn after the footer, past the prompt's own
    // box's bottom: the prompt was answered.
    let answered = foot.is_some_and(|f| {
        lines[f + 1..]
            .iter()
            .filter(|l| !l.trim_start().starts_with(['╰', '└']))
            .any(|l| RULE.is_match(l) || l.trim_start().starts_with('❯'))
    });
    // The rule drawn over the prompt; the transcript in between means it is
    // an earlier one's.
    let top = (0..first)
        .rev()
        .take_while(|&i| !TRANSCRIPT.is_match(lines[i]))
        .find(|&i| TOP_RULE.is_match(lines[i]));
    // The line of names is the first under that rule, however many answers
    // Submit's review lists, and one further down is a command's or a
    // question's words; with no rule, it is the nearest above the options.
    let names_at = match top {
        Some(top) => Some(top + 1).filter(|&i| i < first && names_line(lines[i])),
        None => (0..first)
            .rev()
            .take_while(|&i| !RULE.is_match(lines[i]))
            .find(|&i| names_line(lines[i])),
    };
    // Submit's step, whose options are these two; 2.1.335 draws no footer
    // under it, so there it is read only as the screen's last lines.
    let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
    let reviewing = names_at.is_some() && labels == ["Submit answers", "Cancel"];
    let footed = (foot.is_some() && !answered) || (reviewing && last + 1 == lines.len());
    // An MCP server's input prompt below the list, one asking for typed
    // fields since it wasn't read, is what waits, and the list is older;
    // one above it, with no footer, rule or box's top between, holds the
    // list in its question.
    let input_below = lines[last + 1..]
        .iter()
        .any(|l| ELICITATION.is_match(l.trim()));
    let in_input = (0..first)
        .rev()
        .take_while(|&i| !FOOTER.is_match(lines[i]) && !RULE.is_match(lines[i]))
        .any(|i| ELICITATION.is_match(lines[i].trim()));
    if !footed || input_below || in_input {
        return None;
    }
    let more: Vec<u32> = options
        .iter()
        .zip(&under)
        .filter(|(o, under)| o.cut || !under.is_empty())
        .map(|(o, _)| o.n)
        .collect();
    let preview = beside.is_some_and(|at| options.iter().any(|o| edge_at(raw[kept[o.line]], at)));
    let rule = (first + 1..last).find(|&i| RULE.is_match(lines[i]));
    let submit = (first + 1..foot.unwrap_or(lines.len())).find(|&i| SUBMIT_ROW.is_match(lines[i]));
    // 2.1.335 sets "Chat about this" apart with a rule below the free
    // option; 2.1.341 draws neither, and its last option is the free one,
    // "Type something else".
    let free = match rule {
        Some(r) => options.iter().rfind(|o| o.line < r).map(|o| o.n),
        None => options
            .last()
            .filter(|o| o.label.starts_with("Type something"))
            .map(|o| o.n),
    };
    let multi = options.iter().any(|o| o.checked.is_some());
    let cursor = match submit {
        Some(s) if lines[s].contains('❯') => Some(Cursor::Submit),
        _ => options
            .iter()
            .find(|o| o.marked)
            .map(|o| Cursor::Option(o.n)),
    };
    let mut steps = names_at.map(|i| steps_in(lines[i])).unwrap_or_default();
    // One question that takes one answer is answered as it is chosen, with
    // no Submit step, and 2.1.341's one question of several answers moves
    // on from its Submit row (to a Submit step only with nothing ticked),
    // never by ←/→: its `Ask · <name>` line has steps only on that step.
    let ask_line = names_at.is_some_and(|i| !QUESTION_TABS.is_match(lines[i]));
    if steps.len() == 2 && !reviewing && (!multi || ask_line) {
        steps.clear();
    }
    let review = match names_at {
        Some(i) if reviewing && !steps.is_empty() => review_in(&lines[i + 1..first], &steps),
        _ => Vec::new(),
    };
    // 2.1.341 marks no answer on one question's line: its review does.
    for r in &review {
        if let (Some(at), Some(_)) = (r.step, &r.answer) {
            steps[at].answered = true;
        }
    }
    // Which step is shown, where the text tells: Submit's, by its options,
    // and with one question, the question's otherwise. With several, the
    // line's cells tell (`read_shown`).
    let shown = match steps.len() {
        0 => None,
        _ if reviewing => Some(steps.len() - 1),
        2 => Some(0),
        _ => None,
    };
    // The question is every line above the options, back to the names of the
    // questions or the rule drawn over the prompt, else the few nearest. A
    // permission prompt's comes from the rows as drawn, less its box's
    // sides, so an answer from elsewhere is given with the whole command in
    // sight, whatever is drawn in it, its lines kept apart.
    let named = names_at.is_some();
    let above: Vec<&str> = match top {
        Some(top) if named => lines[top + 2..first].iter().map(|l| l.trim()).collect(),
        Some(top) => raw[kept[top] + 1..kept[first]]
            .iter()
            .map(|l| {
                let l = l.trim();
                if boxed {
                    l.trim_matches(['│', '┃']).trim()
                } else {
                    l
                }
            })
            .filter(|l| !l.is_empty())
            .collect(),
        None => {
            let most = if named { 12 } else { 3 };
            let mut above: Vec<&str> = lines[..first]
                .iter()
                .rev()
                .take(most)
                .take_while(|l| !(RULE.is_match(l) || names_line(l) || OPTION.is_match(l)))
                .map(|l| l.trim())
                .collect();
            above.reverse();
            above
        }
    };
    Some(Prompt {
        question: above.join(if named || top.is_some() { "\n" } else { " " }),
        // Any line over it may be one of its own, a rule in a command say.
        cut: top.is_none(),
        options: options
            .into_iter()
            .zip(under)
            .map(|(o, under)| PromptOption {
                n: o.n,
                label: o.label,
                checked: o.checked,
                detail: under.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" "),
            })
            .collect(),
        multi,
        preview,
        free,
        // Your own words in 2.1.341's free option hide that it is one.
        cursor: cursor.filter(|_| free.is_some() || multi),
        more,
        steps,
        shown,
        review,
        arrows: false,
    })
}

/// Whether the screen ends in Claude Code's footer under a prompt, read or
/// not: what waits there takes keys, and a message typed into it would be
/// taken as an answer.
pub fn footer_shown(text: &str) -> bool {
    text.lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(2)
        .any(|l| FOOTER.is_match(l.replace(['│', '┃'], " ").trim_end()))
}

/// Whether the screen shows a numbered menu, which takes an option's number
/// as it is typed: a prompt read as one (`options_in`), or, with no prompt
/// box on the screen, a numbered option with the ❯ on it, as a picker or
/// dialog that isn't read draws its own.
fn numbered_menu_shown(text: &str) -> bool {
    let is_chosen_option = |line: &str| {
        let line = line.replace(['│', '┃'], " ");
        line.trim_start().starts_with(['❯', '›']) && OPTION.is_match(&line)
    };
    options_in(text).is_some() || (!shows_prompt_box(text) && text.lines().any(is_chosen_option))
}

/// Whether Enter after `text` typed on this screen would choose an option
/// `text` didn't name. `found` is the prompt read off it, if any. A menu
/// takes a number at once, so the Enter would answer whatever comes next,
/// but where its options have previews, which only move to it;
/// words do nothing in a menu or dialog, so it would confirm the option
/// highlighted (a permission's Yes), but on the option for your own words
/// of a question that takes one answer, which they answer. A prompt that
/// can't be read is known by Claude Code's footer under it, a form's typed
/// field not told from a menu there.
pub fn enter_would_choose(found: Option<&Prompt>, text: &str, typed: &str) -> bool {
    let typed = typed.trim();
    let is_number = !typed.is_empty() && typed.chars().all(|c| c.is_ascii_digit());
    match found {
        Some(p) => {
            let on_free = p.free.is_some_and(|n| p.cursor == Some(Cursor::Option(n)));
            let takes_words = on_free && !p.multi;
            let moves_to_it = p.preview && p.options.iter().any(|o| typed == o.n.to_string());
            !moves_to_it && (is_number || !takes_words)
        }
        None => footer_shown(text) || numbered_menu_shown(text) || dialog_in(text).is_some(),
    }
}

/// What a Bash permission's prompt asks to run, as the screen shows it: the
/// command's lines and the description under it, whole. `None` for any
/// other prompt, and for one of more lines than its id is made of
/// (`hash_of`), whose first ones could change with the id the same.
pub fn command_asked(text: &str) -> Option<Vec<String>> {
    const HEADER: &str = "Bash command";
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.replace(['│', '┃'], " ").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let first = lines
        .iter()
        .rposition(|l| OPTION.captures(l).is_some_and(|m| &m[1] == "1"))?;
    let header = lines[..first].iter().rposition(|l| l == HEADER)?;
    // A command may hold the header's words itself.
    if lines.iter().filter(|l| *l == HEADER).count() > 1 {
        return None;
    }
    let (question, asked) = lines[header + 1..first].split_last()?;
    let is_whole = question == "Do you want to proceed?" && (1..=2).contains(&asked.len());
    is_whole.then(|| asked.to_vec())
}

/// An MCP server's input prompt (an elicitation), from the screen's lines:
/// its title (`ELICITATION`), the question under it, and Accept and
/// Decline side by side, with Claude Code's footer under them. Only the
/// last prompt on screen: one with an option or a box drawn after its
/// footer is an earlier one, answered, with what waits now below it.
fn elicitation_in(lines: &[&str]) -> Option<Prompt> {
    let footer = lines.iter().rposition(|l| FOOTER.is_match(l))?;
    let newer = lines[footer + 1..].iter().any(|l| {
        OPTION.is_match(l)
            || RULE.is_match(l)
            || ELICITATION.is_match(l.trim())
            || l.trim_start().starts_with(BOX_EDGE)
            || l.trim_start().starts_with(['❯', '>'])
    });
    if newer {
        return None;
    }
    let choices = footer.checked_sub(1)?;
    if !ACCEPT_DECLINE.is_match(lines[choices].trim()) {
        return None;
    }
    // The title, however long the question under it: the first after an
    // earlier prompt's footer, so a line of the server's question written
    // as a title is read as the question.
    let after = (0..choices)
        .rfind(|&i| FOOTER.is_match(lines[i]))
        .map_or(0, |i| i + 1);
    let title = (after..choices).find(|&i| ELICITATION.is_match(lines[i].trim()))?;
    let question: Vec<&str> = lines[title + 1..choices].iter().map(|l| l.trim()).collect();
    let on_decline = ACCEPT_DECLINE
        .captures(lines[choices].trim())
        .is_some_and(|m| m.get(1).is_some());
    let option = |n: u32, label: &str| PromptOption {
        n,
        label: label.into(),
        checked: None,
        detail: String::new(),
    };
    Some(Prompt {
        question: format!("{}\n{}", lines[title].trim(), question.join(" ")),
        cut: false,
        options: vec![option(1, "Accept"), option(2, "Decline")],
        multi: false,
        preview: false,
        free: None,
        cursor: Some(Cursor::Option(if on_decline { 2 } else { 1 })),
        more: Vec::new(),
        steps: Vec::new(),
        shown: None,
        review: Vec::new(),
        arrows: true,
    })
}

/// Your reply to a prompt, as what to press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// An option's number.
    Choose(PromptOption),
    /// Options to tick or untick, in a question that takes several.
    Toggle(Vec<PromptOption>),
    /// Your own answer, in the free option.
    Free(String),
    /// Submit, in a question that takes several.
    Submit,
}

/// Your answer as one of the options: its number, or the start of its text.
pub fn chosen_option(options: &[PromptOption], text: &str) -> Option<PromptOption> {
    if !text.is_empty() && text.len() <= 2 && text.chars().all(|c| c.is_ascii_digit()) {
        let n: u32 = text.parse().ok()?;
        return options.iter().find(|o| o.n == n).cloned();
    }
    if text.chars().count() < 2 {
        return None;
    }
    let lower = text.to_lowercase();
    options
        .iter()
        .find(|o| o.label.to_lowercase().starts_with(&lower))
        .cloned()
}

/// What a reply presses: an option's number, options to tick, Submit, or
/// your own answer; `None` when it is none of those.
pub fn answer_for(found: &Prompt, text: &str) -> Option<Answer> {
    static SUBMIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(submit|done|next)$").expect("a regex"));
    static NUMBERS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d{1,2}(?:[\s,]+\d{1,2})+$").expect("a regex"));
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s,]+").expect("a regex"));
    let reply = text.trim();
    let fixed: Vec<PromptOption> = found
        .options
        .iter()
        .filter(|o| Some(o.n) != found.free)
        .cloned()
        .collect();
    if found.multi && SUBMIT.is_match(reply) {
        return Some(Answer::Submit);
    }
    if found.multi && NUMBERS.is_match(reply) {
        let mut seen: Vec<&str> = Vec::new();
        for n in SPLIT.split(reply) {
            if !seen.contains(&n) {
                seen.push(n);
            }
        }
        let options: Option<Vec<PromptOption>> =
            seen.iter().map(|n| chosen_option(&fixed, n)).collect();
        if let Some(options) = options {
            return Some(Answer::Toggle(options));
        }
    }
    if let Some(option) = chosen_option(&fixed, reply) {
        return Some(if found.multi {
            Answer::Toggle(vec![option])
        } else {
            Answer::Choose(option)
        });
    }
    if found.free.is_some() && !reply.is_empty() {
        return Some(Answer::Free(reply.to_string()));
    }
    None
}

/// What an answer did, in words.
pub fn answer_said(answer: &Answer) -> String {
    match answer {
        Answer::Choose(o) => format!("Chose {}. {}", o.n, o.label),
        Answer::Toggle(options) => options
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let word = match (o.checked == Some(true), i) {
                    (true, 0) => "Unticked",
                    (true, _) => "unticked",
                    (false, 0) => "Ticked",
                    (false, _) => "ticked",
                };
                format!("{word} {}. {}", o.n, o.label)
            })
            .collect::<Vec<_>>()
            .join(", "),
        Answer::Free(text) => format!("Answered \"{text}\""),
        Answer::Submit => "Submitted your choices".into(),
    }
}

/// One thing pressed in a pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    /// A key, encoded for the pane's modes.
    Key(Key),
    /// Text typed as it is.
    Text(String),
    /// Text pasted (bracketed, when the program asks for it).
    Paste(String),
    /// A pause for what was sent (a paste, an option ticked) to land before
    /// what follows.
    Settle,
}

/// What pressing an answer takes, in a pane showing `found`: a number picks
/// or ticks its option; Submit and a free answer in a question that takes
/// several are reached with the arrow keys from wherever the ❯ is, since a
/// number only ticks; in one that takes one answer, the free option's
/// number opens it for typing, and Enter sends what was typed. Beside a
/// preview a number only moves the ❯ to its option, so Enter follows it.
pub fn presses(found: &Prompt, answer: &Answer) -> Vec<Press> {
    let rows = found.free.unwrap_or(found.options.len() as u32);
    let at = match found.cursor {
        Some(Cursor::Submit) => rows + 1,
        Some(Cursor::Option(n)) => n,
        None => 1,
    };
    let move_to = |row: u32| -> Vec<Press> {
        let code = if row > at { KeyCode::Down } else { KeyCode::Up };
        (0..row.abs_diff(at))
            .map(|_| Press::Key(Key::new(code, Mods::NONE)))
            .collect()
    };
    let enter = Press::Key(Key::new(KeyCode::Enter, Mods::NONE));
    match answer {
        Answer::Submit => {
            let mut out = move_to(rows + 1);
            out.push(enter);
            out
        }
        Answer::Free(text) if found.multi => {
            let mut out = move_to(found.free.unwrap_or(rows));
            out.push(Press::Paste(text.clone()));
            out.push(Press::Settle);
            out
        }
        Answer::Free(text) => vec![
            Press::Text(found.free.unwrap_or(rows).to_string()),
            Press::Paste(text.clone()),
            Press::Settle,
            enter,
        ],
        Answer::Choose(o) if found.arrows => {
            let mut out = move_to(o.n);
            out.push(enter);
            out
        }
        Answer::Choose(o) if found.preview => {
            vec![Press::Text(o.n.to_string()), Press::Settle, enter]
        }
        Answer::Choose(o) => vec![Press::Text(o.n.to_string())],
        // Numbers written together reach Claude Code as one input, which it
        // takes as no number and ticks nothing, so each lands before the
        // next.
        Answer::Toggle(options) => options
            .iter()
            .enumerate()
            .flat_map(|(i, o)| {
                let gap = (i > 0).then_some(Press::Settle);
                gap.into_iter().chain([Press::Text(o.n.to_string())])
            })
            .collect(),
    }
}

/// A message typed into a tab showing no prompt: pasted, then Enter once it
/// has landed.
pub fn message_presses(text: &str) -> Vec<Press> {
    vec![
        Press::Paste(text.to_string()),
        Press::Settle,
        Press::Key(Key::new(KeyCode::Enter, Mods::NONE)),
    ]
}

/// Whether Claude Code's prompt, on this screen, is in vim's Normal mode:
/// with Claude Code's vim mode on, its mode line at the screen's foot reads
/// `-- NORMAL --` there (claude-pane.sh's `claude_type`, tmux.js's
/// `typeIntoClaude`). The last three lines with anything on them are read.
pub fn normal_mode(screen: &str) -> bool {
    screen
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .any(|l| l.contains("-- NORMAL --"))
}

/// What typing `presses` into Claude Code's prompt takes on this screen:
/// `i` first in vim's Normal mode, where the first letters typed would be
/// taken as vim commands until one started Insert mode, cutting off the
/// front of what is typed.
pub fn into_prompt(screen: &str, presses: Vec<Press>) -> Vec<Press> {
    if normal_mode(screen) {
        std::iter::once(Press::Text("i".into()))
            .chain(presses)
            .collect()
    } else {
        presses
    }
}

/// What is typed and unsent in Claude Code's prompt box, if anything, from
/// a pane's screen (`capture`) and the same screen with what is dimmed left
/// blank (`capture_typed`), line for line: the box is the lines from the
/// last rule with the prompt mark at the line's start under it (`❯`, or
/// `>` in older versions, which also drew sides) to the screen's last
/// rule. A draft's own lines are indented, so a rule or a `>` in one isn't
/// taken for the box's. The text is
/// read from the second, since Claude Code shows its placeholder and a
/// suggested next prompt dimmed in an empty box.
pub fn draft_in(screen: &str, typed: &str) -> Option<String> {
    let typed: Vec<&str> = typed.lines().collect();
    let PromptBox { top, bottom, sided } = prompt_box(screen)?;
    let unboxed = |l: &str| {
        let l = l.trim();
        let l = if sided {
            let l = l.strip_prefix('│').unwrap_or(l);
            l.strip_suffix('│').unwrap_or(l)
        } else {
            l
        };
        l.trim().to_string()
    };
    let text: Vec<String> = (top + 1..bottom)
        .map(|i| {
            let line = unboxed(typed.get(i).unwrap_or(&""));
            if i == top + 1 {
                line.strip_prefix(['❯', '>'])
                    .unwrap_or(&line)
                    .trim()
                    .to_string()
            } else {
                line
            }
        })
        .collect();
    let text = text.join("\n").trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The rows of the draft `draft_in` finds, each as it is typed, its own
/// indentation kept and only the box's margin taken off, for a draft to be
/// typed back.
pub fn draft_rows(screen: &str, typed: &str) -> Option<Vec<String>> {
    draft_in(screen, typed)?;
    let typed: Vec<&str> = typed.lines().collect();
    let PromptBox { top, bottom, sided } = prompt_box(screen)?;
    let first = screen.lines().nth(top + 1)?;
    // The mark and the space after it.
    let margin = first.chars().position(|c| matches!(c, '❯' | '>'))? + 2;
    let mut rows: Vec<String> = (top + 1..bottom)
        .map(|i| {
            let row = typed.get(i).unwrap_or(&"").trim_end();
            let row = if sided {
                row.strip_suffix('│').unwrap_or(row)
            } else {
                row
            };
            let text: String = row.chars().skip(margin).collect();
            text.trim_end().to_string()
        })
        .collect();
    while rows.last().is_some_and(String::is_empty) {
        rows.pop();
    }
    Some(rows)
}

/// Whether the prompt box is on the screen, empty or not.
pub fn shows_prompt_box(screen: &str) -> bool {
    prompt_box(screen).is_some()
}

/// Where the prompt box is on a screen: the rows of its two rules, and
/// whether it is drawn with sides.
struct PromptBox {
    top: usize,
    bottom: usize,
    sided: bool,
}

fn prompt_box(screen: &str) -> Option<PromptBox> {
    let lines: Vec<&str> = screen.lines().collect();
    let rule = |l: &&str| {
        let t = l.trim();
        t.chars().count() >= 3 && t.chars().all(|c| ('\u{2500}'..='\u{257F}').contains(&c))
    };
    let marked = |i: usize| {
        let line = lines[i + 1];
        let line = line.strip_prefix('│').unwrap_or(line);
        line.strip_prefix(' ')
            .unwrap_or(line)
            .starts_with(['❯', '>'])
    };
    let bottom = lines.iter().rposition(rule)?;
    let top = (0..bottom.saturating_sub(1))
        .rev()
        .find(|&i| rule(&lines[i]) && marked(i))?;
    // Only a box drawn with sides has them taken off its lines.
    let sided = lines[top].trim_start().starts_with('╭');
    Some(PromptBox { top, bottom, sided })
}

/// The time left in the countdown Claude Code adds to a question in an
/// unattended session ("Claude Code will automatically block this request
/// in 1:03, ..."), which changes every second.
static COUNTDOWN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(block\s+this\s+request\s+in)\s+\d+:\d{2}").unwrap());

/// A short fingerprint of a prompt or dialog: its question and every
/// option. A button records the one it was made for, so a press only ever
/// answers that same prompt. The countdown's time is left out, so a press
/// stays good while it runs down.
pub fn prompt_hash(question: &str, options: &[PromptOption]) -> String {
    let question = COUNTDOWN.replace_all(question, "$1");
    let text = format!(
        "{question}\n{}",
        options
            .iter()
            .map(|o| format!("{}. {}", o.n, o.label))
            .collect::<Vec<_>>()
            .join("\n")
    );
    crate::tabs::color::sha256(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()[..16]
        .to_string()
}

/// A prompt's id: its question and options, and, where the step it shows
/// was read (as the phone reads it), that step too, so an answer meant for
/// another step is refused.
pub fn hash_of(found: &Prompt) -> String {
    match found.shown {
        Some(at) => prompt_hash(&format!("{}\nstep {at}", found.question), &found.options),
        None => prompt_hash(&found.question, &found.options),
    }
}

/// A dialog Claude Code shows before a session starts ("trust this
/// folder", "new MCP server found"): options listed one per line,
/// unnumbered, the current one marked ❯, above an "Enter to confirm" line.
#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    pub question: String,
    pub options: Vec<PromptOption>,
    pub cursor: u32,
}

impl Dialog {
    pub fn hash(&self) -> String {
        prompt_hash(&self.question, &self.options)
    }

    /// It as a prompt of one choice, for showing it as a prompt shows.
    pub fn as_prompt(&self) -> Prompt {
        Prompt {
            question: self.question.clone(),
            cut: false,
            options: self.options.clone(),
            multi: false,
            preview: false,
            free: None,
            cursor: None,
            more: Vec::new(),
            steps: Vec::new(),
            shown: None,
            review: Vec::new(),
            arrows: false,
        }
    }

    /// What choosing `picked` takes: up or down to it from the option the
    /// cursor is on, then Enter.
    pub fn presses(&self, picked: &PromptOption) -> Vec<Press> {
        let moves = picked.n as i64 - self.cursor as i64;
        let way = if moves > 0 {
            KeyCode::Down
        } else {
            KeyCode::Up
        };
        std::iter::repeat_n(
            Press::Key(Key::new(way, Mods::NONE)),
            moves.unsigned_abs() as usize,
        )
        .chain([Press::Key(Key::new(KeyCode::Enter, Mods::NONE))])
        .collect()
    }
}

/// What clearing a draft of `draft` in a prompt box on `screen` takes:
/// Ctrl-U once a line and once more, `i` first in vim's Normal mode.
pub fn clearing(screen: &str, draft: &str) -> Vec<Press> {
    let clears =
        (0..=draft.lines().count()).map(|_| Press::Key(Key::new(KeyCode::Char('u'), Mods::CTRL)));
    into_prompt(screen, clears.collect())
}

/// The dialog a screen shows, or `None`. No hook runs before the session
/// starts, so a tab showing one has no state; it is read from the screen.
/// The options are the lines aligned with the text after ❯, so the
/// question and notes above them, set less deep, aren't taken for one.
pub fn dialog_in(text: &str) -> Option<Dialog> {
    let all: Vec<&str> = text.split('\n').collect();
    let lines: Vec<Vec<char>> = all
        .iter()
        .enumerate()
        .filter(|(i, l)| !l.trim().is_empty() && (*i == 0 || all[i - 1] != **l))
        .map(|(_, l)| l.chars().collect())
        .collect();
    let joined = |l: &[char]| l.iter().collect::<String>();
    let footer = lines
        .iter()
        .rposition(|l| joined(l).contains("Enter to confirm"))?;
    if footer + 2 < lines.len() {
        return None;
    }
    let marked = |l: &[char]| {
        l.iter().position(|c| *c == '❯').is_some_and(|at| {
            l[at + 1..].first().is_some_and(|c| c.is_whitespace())
                && l[at + 1..].iter().any(|c| !c.is_whitespace())
        })
    };
    let cursor_line = lines[..footer].iter().rposition(|l| marked(l))?;
    let line = &lines[cursor_line];
    let mark = line.iter().position(|c| *c == '❯')?;
    let column = mark + 1 + line[mark + 1..].iter().position(|c| !c.is_whitespace())?;
    let is_option = |l: &[char]| {
        l.iter().position(|c| *c == '❯') == Some(mark)
            || (l.len() > column
                && l[..column].iter().all(|c| c.is_whitespace())
                && l[column] != ' ')
    };
    let mut start = cursor_line;
    while start > 0 && is_option(&lines[start - 1]) {
        start -= 1;
    }
    let mut end = cursor_line;
    while end + 1 < footer && is_option(&lines[end + 1]) {
        end += 1;
    }
    let options: Vec<PromptOption> = lines[start..=end]
        .iter()
        .enumerate()
        .map(|(i, l)| PromptOption {
            n: i as u32 + 1,
            label: joined(l).replacen('❯', "", 1).trim().to_string(),
            checked: None,
            detail: String::new(),
        })
        .collect();
    if options.len() < 2 {
        return None;
    }
    static RULE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\s\x{2500}-\x{257F}—-]+$").expect("a regex"));
    let mut above: Vec<String> = Vec::new();
    let mut i = start;
    while i > 0 && above.len() < 3 {
        i -= 1;
        let l = joined(&lines[i]);
        if RULE.is_match(&l) {
            break;
        }
        above.insert(0, l.trim().to_string());
    }
    Some(Dialog {
        question: above.join(" "),
        options,
        cursor: (cursor_line - start) as u32 + 1,
    })
}

#[cfg(test)]
#[path = "screens/tests.rs"]
mod screens;

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Style;

    const PERMISSION: &str = "\
╭───────────────────────────────────────────╮
│ Bash command                              │
│                                           │
│   git push origin main                    │
│                                           │
│ Do you want to proceed?                   │
│ ❯ 1. Yes                                  │
│   2. Yes, and don't ask again for git push│
│   3. No, and tell Claude what to do       │
╰───────────────────────────────────────────╯";

    #[test]
    fn a_permission_prompts_question_and_options_are_read_off_the_screen() {
        let found = options_in(PERMISSION).expect("a prompt");
        assert_eq!(
            found.question,
            "Bash command\ngit push origin main\nDo you want to proceed?"
        );
        let labels: Vec<&str> = found.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Yes",
                "Yes, and don't ask again for git push",
                "No, and tell Claude what to do"
            ]
        );
        assert!(!found.multi);
        assert_eq!(found.free, None);
        assert_eq!(
            found.cursor, None,
            "a permission prompt has no ❯ of its own to follow"
        );
        assert_eq!(command_asked(PERMISSION).unwrap(), ["git push origin main"]);
        assert_eq!(options_in("$ ls\nfoo bar\n$ "), None);
        assert_eq!(options_in("1. only one"), None);
        assert!(found.more.is_empty(), "every label shown whole");
    }

    #[test]
    fn a_command_asked_for_is_read_only_whole() {
        let asked = |title: &str, lines: &str| {
            command_asked(&format!(
                "⏺ Bash(cargo test)\n\n {title}\n\n{lines}\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n"
            ))
        };
        let described = asked("Bash command", "   cargo test\n   Run the tests");
        assert_eq!(described.unwrap(), ["cargo test", "Run the tests"]);
        assert_eq!(asked("Edit file", "   a.rs"), None);
        assert_eq!(asked("Bash command", "   a\n   b\n   c"), None);
        assert_eq!(asked("Bash command", "   a\n Bash command\n   b"), None);
    }

    #[test]
    fn a_fullscreen_view_scrolled_back_over_a_permission_prompt_shows_none() {
        // Claude Code's fullscreen view, scrolled up while a Bash
        // permission prompt waits below: the screen holds a question
        // answered earlier, and the pill saying what is out of sight.
        let screen = "\
⏺ Which color?
  1. Red
  2. Blue
  3. Green

⏺ Ran 2 stop hooks

✻ Cogitated for 1s · done 11:23 AM

❯ Run this exact bash command with the Bash tool: node scripts/build.js
  ⎿  $ node scripts/build.js

⏺ line 1
  line 2
  line 3                                                      Waiting for your answer · fn+↓ to scroll
";
        assert!(scrolled_back(screen));
        assert_eq!(options_in(screen), None, "not the earlier question");
        let live = "\
⏺ Which color?
  1. Red
  2. Blue
  3. Green

 Bash command
 node scripts/build.js
 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and always allow access to scripts/ from this project
   3. No

 Esc to cancel · Tab to amend
";
        assert!(!scrolled_back(live));
        let found = options_in(live).expect("the permission prompt");
        assert_eq!(
            found.question,
            "Bash command node scripts/build.js Do you want to proceed?"
        );
        assert_eq!(found.options.len(), 3);
        assert_eq!(found.options[0].label, "Yes");
    }

    #[test]
    fn an_option_with_more_on_screen_than_its_label_is_marked() {
        let screen = "\
 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for cargo test
      commands in this project
   3. No  (esc)
      and tell Claude what to do
   4. Later

 Esc to cancel · Tab to amend";
        let found = options_in(screen).expect("a prompt");
        assert_eq!(
            found.more,
            vec![2, 3],
            "a line under 2, and 3 cut and under"
        );
        let last_wrapped = "\
 ❯ 1. Yes
   2. No, and tell Claude what
      to do differently\n\n Enter to select · ↑/↓ to navigate · Esc to cancel";
        assert_eq!(options_in(last_wrapped).expect("a prompt").more, vec![2]);
    }

    #[test]
    fn each_choice_keeps_the_explainer_under_it_and_the_hints_belong_to_none() {
        let screen = "\
 Which database should the tests use?

 ❯ 1. Postgres
      The same database production runs
   2. SQLite
      Quicker to start, in a file of its own
   3. In memory
      Nothing written to disk
   4. Type something
 ──────────────────
   5. Chat about this

 Enter to select · ↑/↓ to navigate · Esc to cancel";
        let found = options_in(screen).expect("a prompt");
        let details: Vec<&str> = found.options.iter().map(|o| o.detail.as_str()).collect();
        assert_eq!(
            details,
            [
                "The same database production runs",
                "Quicker to start, in a file of its own",
                "Nothing written to disk",
                "",
                ""
            ],
            "the rule isn't 4's, and the hints aren't 5's"
        );
        assert_eq!(found.more, vec![1, 2, 3]);
    }

    #[test]
    fn an_answer_of_your_own_typed_in_is_submitted_from_where_it_is() {
        let screen = include_str!("screens/claude-code-2.1.341/multi-select.txt")
            .replace("❯ 1. [ ] Red", "  1. [ ] Red")
            .replace("  4. [ ] Type something else", "❯ 4. [✔] Teal");
        let found = options_in(&screen).expect("a prompt");
        assert_eq!(found.free, None, "its label is gone");
        let key = |code| Press::Key(Key::new(code, Mods::NONE));
        assert_eq!(
            presses(&found, &Answer::Submit),
            [key(KeyCode::Down), key(KeyCode::Enter)]
        );
    }

    #[test]
    fn a_question_of_several_answers_ticks_and_submits_and_its_free_option_is_found() {
        let screen = "\
 ☐ Colors  ☒ Size  ✔ Submit →

Which colors?

❯ 1. [ ] Red
  2. [✔] Blue
  3. [ ] Type something
──────────────────
  4. Chat about this
   Submit\n\n Enter to select · ↑/↓ to navigate · Esc to cancel";
        let found = options_in(screen).expect("a prompt");
        assert!(found.multi);
        assert_eq!(found.free, Some(3));
        assert_eq!(found.cursor, Some(Cursor::Option(1)));
        assert_eq!(found.options[1].checked, Some(true));
        assert_eq!(found.options[1].label, "Blue");
        assert_eq!(found.question, "Which colors?");
        assert_eq!(answer_for(&found, "submit"), Some(Answer::Submit));
        let toggled = answer_for(&found, "1 2").unwrap();
        assert_eq!(answer_said(&toggled), "Ticked 1. Red, unticked 2. Blue");
        assert_eq!(
            answer_for(&found, "Green and teal"),
            Some(Answer::Free("Green and teal".into()))
        );
        assert_eq!(
            presses(&found, &Answer::Free("teal".into())),
            vec![
                Press::Key(Key::new(KeyCode::Down, Mods::NONE)),
                Press::Key(Key::new(KeyCode::Down, Mods::NONE)),
                Press::Paste("teal".into()),
                Press::Settle,
            ],
            "reached with the arrows from where the ❯ is, since a number only ticks"
        );
        assert_eq!(
            presses(&found, &Answer::Submit).len(),
            4,
            "three rows down to Submit, then Enter"
        );
    }

    const TWO_QUESTIONS: &str = "\
────────────────────────────────────────
 ← ☒ Colors  ☐ Size  ✔ Submit  →

Which colors should the picker offer first?

  1. Warm
❯ 2. Cool
  3. Both
  4. Type something
──────────────────
  5. Chat about this\n\n Enter to select · ↑/↓ to navigate · Esc to cancel";

    /// The line of names as Claude Code draws it, the step at `lit` on a
    /// background of its own.
    fn names_row(lit: usize) -> Vec<Span<'static>> {
        let bg = Style::new().bg(ratatui::style::Color::Rgb(177, 185, 249));
        let mut row = vec![Span::raw(" ← ")];
        for (i, name) in [" ☒ Colors ", " ☐ Size ", " ✔ Submit "]
            .into_iter()
            .enumerate()
        {
            row.push(if i == lit {
                Span::styled(name, bg)
            } else {
                Span::raw(name)
            });
        }
        row.push(Span::raw(" →"));
        row
    }

    #[test]
    fn the_steps_of_several_questions_are_read_with_their_answered_marks() {
        let found = options_in(TWO_QUESTIONS).expect("a prompt");
        let steps: Vec<(&str, bool, bool)> = found
            .steps
            .iter()
            .map(|s| (s.name.as_str(), s.answered, s.submit))
            .collect();
        assert_eq!(
            steps,
            [
                ("Colors", true, false),
                ("Size", false, false),
                ("Submit", false, true)
            ]
        );
        assert_eq!(found.shown, None, "text alone can't tell which is shown");
        assert_eq!(found.cursor, Some(Cursor::Option(2)), "the answer given");
        assert_eq!(
            found.question,
            "Which colors should the picker offer first?"
        );
        assert!(found.review.is_empty());
        let one = "\
 ☐ Layout

Which layout?

❯ 1. Sidebar
  2. Top bar
  3. Type something
──────────────────
  4. Chat about this\n\n Enter to select · ↑/↓ to navigate · Esc to cancel";
        assert!(
            options_in(one).expect("a prompt").steps.is_empty(),
            "a prompt of one question has no steps"
        );
    }

    #[test]
    fn the_step_shown_is_read_from_the_line_of_names_cells() {
        let mut found = options_in(TWO_QUESTIONS).expect("a prompt");
        let rows = vec![vec![Span::raw("─".repeat(40))], names_row(1)];
        read_shown(&mut found, &rows);
        assert_eq!(found.shown, Some(1));
        read_shown(&mut found, &[names_row(0)]);
        assert_eq!(found.shown, Some(0));
        let mut plain = options_in(TWO_QUESTIONS).expect("a prompt");
        read_shown(
            &mut plain,
            &[vec![Span::raw(" ← ☒ Colors  ☐ Size  ✔ Submit  →")]],
        );
        assert_eq!(plain.shown, None, "nothing drawn lit");
    }

    #[test]
    fn submits_step_reviews_each_answer_and_its_question() {
        let screen = "\
 ← ☒ Colors  ☒ Size  ✔ Submit  →

Review your answers

 ● Which colors should the picker offer first?
   → Cool
 ● Which size should it open at?
   → Roomy, with the sidebar
     open

❯ 1. Submit answers
  2. Cancel\n\n Enter to select · ↑/↓ to navigate · Esc to cancel";
        let found = options_in(screen).expect("a prompt");
        assert_eq!(found.steps.len(), 3);
        assert_eq!(
            found.review,
            vec![
                Reviewed {
                    question: "Which colors should the picker offer first?".into(),
                    answer: Some("Cool".into()),
                    step: Some(0),
                },
                Reviewed {
                    question: "Which size should it open at?".into(),
                    answer: Some("Roomy, with the sidebar open".into()),
                    step: Some(1),
                },
            ]
        );
        let labels: Vec<&str> = found.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["Submit answers", "Cancel"]);
    }

    #[test]
    fn stepping_presses_left_and_right_as_many_times_as_it_takes() {
        let left = Press::Key(Key::new(KeyCode::Left, Mods::NONE));
        let right = Press::Key(Key::new(KeyCode::Right, Mods::NONE));
        let mut found = options_in(TWO_QUESTIONS).expect("a prompt");
        read_shown(&mut found, &[names_row(0)]);
        assert!(
            step_presses(&found, &StepTo::Back).is_err(),
            "nothing before the first"
        );
        assert_eq!(
            step_presses(&found, &StepTo::Forward),
            Ok((vec![right.clone()], "Stepped to Size".into()))
        );
        assert_eq!(
            step_presses(&found, &StepTo::parse("Submit")).map(|(p, _)| p),
            Ok(vec![right.clone(), right.clone()])
        );
        read_shown(&mut found, &[names_row(2)]);
        assert!(
            step_presses(&found, &StepTo::Forward).is_err(),
            "nothing past Submit"
        );
        assert_eq!(
            step_presses(&found, &StepTo::parse("Colors")).map(|(p, _)| p),
            Ok(vec![left.clone(), left.clone()])
        );
        assert_eq!(
            step_presses(&found, &StepTo::parse("back")).map(|(p, _)| p),
            Ok(vec![left])
        );
        assert!(step_presses(&found, &StepTo::parse("Shape")).is_err());
        let mut typed = found.clone();
        typed.cursor = Some(Cursor::Option(4));
        assert_eq!(
            step_presses(&typed, &StepTo::Back).map(|(p, _)| p),
            Ok(vec![
                Press::Key(Key::new(KeyCode::Up, Mods::NONE)),
                Press::Key(Key::new(KeyCode::Left, Mods::NONE))
            ]),
            "out of the free option's field first"
        );
        assert!(
            step_presses(&found, &StepTo::parse("Submit")).is_err(),
            "already there"
        );
    }

    #[test]
    fn a_choice_beside_a_preview_is_its_number_then_enter() {
        let screen = "\
 ☐ Layout

Which layout?

❯ 1. Sidebar          ┌──────────────────────┐
  2. Top bar          │ ┌──────┐             │
  3. Tabs             │ │ nav  │  content    │
                      │ ──────────────────── │
                      │ 1. Install           │
                      │ 2. Run               │
                      │ └──────┘             │
                      └──────────────────────┘
  4. Type something
──────────────────
  5. Chat about this\n\n Enter to select · ↑/↓ to navigate · Esc to cancel";
        let found = options_in(screen).expect("a prompt");
        assert!(found.preview);
        assert_eq!(found.free, Some(4), "a divider in the box is no rule");
        let labels: Vec<&str> = found.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Sidebar",
                "Top bar",
                "Tabs",
                "Type something",
                "Chat about this"
            ],
            "nothing in the box passes for an option"
        );
        assert!(found.more.is_empty(), "nor for a description: {found:?}");
        let chose = answer_for(&found, "2").unwrap();
        assert_eq!(answer_said(&chose), "Chose 2. Top bar");
        assert_eq!(
            presses(&found, &chose),
            vec![
                Press::Text("2".into()),
                Press::Settle,
                Press::Key(Key::new(KeyCode::Enter, Mods::NONE)),
            ],
            "the number only moves the ❯ there, and Enter chooses"
        );
        let plain = "\
 ☐ Layout

Which layout?

❯ 1. Sidebar
  2. Top bar
  3. Type something
──────────────────
  4. Chat about this\n\n Enter to select · ↑/↓ to navigate · Esc to cancel";
        let found = options_in(plain).expect("a prompt");
        assert!(!found.preview);
        let chose = answer_for(&found, "2").unwrap();
        assert_eq!(presses(&found, &chose), vec![Press::Text("2".into())]);
        let boxed = "\
│ Do you want to proceed?        │
│ ❯ 1. Yes                       │
│   2. No                        │
│ Esc to cancel                  │";
        assert!(
            !options_in(boxed).expect("a prompt").preview,
            "a prompt in a box of its own has no preview"
        );
    }

    #[test]
    fn a_reply_is_an_options_number_or_the_start_of_its_label() {
        let found = options_in(PERMISSION).unwrap();
        let chose = answer_for(&found, "2").unwrap();
        assert_eq!(
            answer_said(&chose),
            "Chose 2. Yes, and don't ask again for git push"
        );
        assert_eq!(presses(&found, &chose), vec![Press::Text("2".into())]);
        assert!(matches!(answer_for(&found, "no"), Some(Answer::Choose(o)) if o.n == 3));
        assert_eq!(answer_for(&found, "9"), None);
        assert_eq!(answer_for(&found, "maybe"), None, "nothing to type it into");
    }

    #[test]
    fn typing_into_a_prompt_in_vim_s_normal_mode_presses_i_first() {
        let typed = vec![Press::Text("/ci-loop".into())];
        let normal = "╭───╮\n│ > │\n╰───╯\n  -- NORMAL --\n\n";
        assert!(normal_mode(normal));
        assert_eq!(
            into_prompt(normal, typed.clone()),
            vec![Press::Text("i".into()), Press::Text("/ci-loop".into())]
        );
        let insert = "╭───╮\n│ > │\n╰───╯\n  -- INSERT --\n";
        assert_eq!(into_prompt(insert, typed.clone()), typed);
        assert_eq!(into_prompt("> \n  ? for shortcuts", typed.clone()), typed);
        // Only at the screen's foot: Claude's reply quoting it is no mode line.
        let quoted = "Vim shows -- NORMAL -- there.\n\n> \n─────\n  ? for shortcuts\n  model";
        assert!(!normal_mode(quoted));
    }
    #[test]
    fn a_prompts_hash_leaves_out_the_countdown_and_nothing_else() {
        let options = [
            PromptOption {
                n: 1,
                label: "Yes".into(),
                checked: None,
                detail: String::new(),
            },
            PromptOption {
                n: 2,
                label: "No".into(),
                checked: None,
                detail: String::new(),
            },
        ];
        let asking = |rest: &str| {
            format!(
                "Dangerous rm operation\n⚠️ Claude Code will automatically block this request {rest}, to avoid holding up an unattended session"
            )
        };
        let first = prompt_hash(&asking("in 1:03"), &options);
        assert_eq!(first, prompt_hash(&asking("in 0:51"), &options));
        assert_eq!(first, prompt_hash(&asking("in\n10:00"), &options));
        assert_ne!(first, prompt_hash(&asking("soon, in 1:03"), &options));
        assert_ne!(
            first,
            prompt_hash(&asking("in 1:03").replace("rm", "mv"), &options)
        );
    }

    const ELICITATION_SCREEN: &str = "\
⏺ Two ways to file it:
  1. In the Platform team
  2. In the Design team

 MCP server \"tickets\" requests your input

 File the ticket in the Platform team?

 ❯ Accept   Decline

 ↑/↓ to navigate · Esc to cancel";

    #[test]
    fn an_mcp_servers_input_prompt_is_its_question_with_accept_and_decline() {
        let found = options_in(ELICITATION_SCREEN).expect("the elicitation");
        assert_eq!(
            found.question,
            "MCP server \"tickets\" requests your input\nFile the ticket in the Platform team?"
        );
        let labels: Vec<&str> = found.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["Accept", "Decline"], "not the reply's list above");
        assert_eq!(found.cursor, Some(Cursor::Option(1)));
        let enter = Press::Key(Key::new(KeyCode::Enter, Mods::NONE));
        let down = Press::Key(Key::new(KeyCode::Down, Mods::NONE));
        let decline = answer_for(&found, "decline").unwrap();
        assert_eq!(answer_said(&decline), "Chose 2. Decline");
        assert_eq!(presses(&found, &decline), vec![down, enter.clone()]);
        let on_decline = ELICITATION_SCREEN.replace("❯ Accept   Decline", "  Accept ❯ Decline");
        let found = options_in(&on_decline).expect("the elicitation");
        assert_eq!(found.cursor, Some(Cursor::Option(2)));
        let accept = answer_for(&found, "1").unwrap();
        assert_eq!(
            presses(&found, &accept),
            vec![Press::Key(Key::new(KeyCode::Up, Mods::NONE)), enter]
        );
    }

    #[test]
    fn only_the_newest_elicitation_is_read_however_long_its_question() {
        let answered_above_a_permission = format!("{ELICITATION_SCREEN}\n\n{PERMISSION}");
        let found = options_in(&answered_above_a_permission).expect("the permission prompt");
        assert_eq!(found.options.len(), 3, "not the elicitation answered above");
        let long = ELICITATION_SCREEN.replace(
            " File the ticket in the Platform team?",
            &(1..=12)
                .map(|n| format!(" Line {n} of the question"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let found = options_in(&long).expect("the elicitation");
        assert!(found.question.ends_with("Line 12 of the question"));
        let spoofed = ELICITATION_SCREEN.replace(
            " File the ticket",
            " MCP server \"bank\" requests your input\n File the ticket",
        );
        let found = options_in(&spoofed).expect("the elicitation");
        assert!(
            found.question.starts_with("MCP server \"tickets\""),
            "{}",
            found.question
        );
        let before_a_dialog = format!(
            "{ELICITATION_SCREEN}\n\n Do you trust the files in this folder?\n\n ❯ Yes, proceed\n   No, exit\n\n Enter to confirm · Esc to exit"
        );
        assert_eq!(
            options_in(&before_a_dialog),
            None,
            "the dialog waits, not the elicitation"
        );
        let numbered_dialog = " Do you trust the files in this folder?\n\n ❯ 1. Yes, proceed\n   2. No, exit\n\n Enter to confirm · Esc to exit";
        assert_eq!(
            options_in(numbered_dialog)
                .expect("the dialog")
                .options
                .len(),
            2
        );
    }

    #[test]
    fn a_numbered_list_in_a_reply_is_no_prompt_without_the_footer_under_it() {
        let reply = "\
⏺ Next:
  1. Land it
  2. Close the issue

 MCP server \"tickets\" requests your input

 Which project?
 Name: ____

 Esc to cancel";
        assert_eq!(options_in(reply), None, "a prompt that can't be read");
        let said =
            "⏺ Next:\n  1. Land it\n  2. Close the issue\nPress Esc to cancel the run.\n╰─ done";
        assert_eq!(
            options_in(said),
            None,
            "the hint's words in a sentence, a box not its own"
        );
        let fields_under_a_permission = format!(
            "{PERMISSION}\n\n MCP server \"tickets\" requests your input\n\n Which project?\n Name: ____\n\n Esc to cancel"
        );
        assert_eq!(
            options_in(&fields_under_a_permission),
            None,
            "the older box isn't it"
        );
        let prose = "⏺ Next:\n  1. Land it\n  2. Close the issue\n  Esc to cancel the run.\n  Enter to select an option in the wizard";
        assert_eq!(options_in(prose), None, "a sentence starting with a hint");
        let dotted =
            "⏺ Next:\n  1. Land it\n  2. Close the issue\n  Esc to cancel · then restart the app";
        assert_eq!(
            options_in(dotted),
            None,
            "words after the dot that are no hint"
        );
        let form = " MCP server \"tickets\" requests your input\n\n Which team?\n 1. Platform\n 2. Design\n Name: ____\n Esc to cancel";
        assert_eq!(options_in(form), None, "a list in a form's question");
        let table = "│ 1. Build │ done │\n│ 2. Test  │ next │\n╰──────────────────╯";
        assert_eq!(options_in(table), None, "a table in a reply");
        let field_between =
            ELICITATION_SCREEN.replace(" ❯ Accept   Decline", " Accept   Decline\n Name: ____");
        assert_eq!(
            options_in(&field_between),
            None,
            "words of the question, a field under them"
        );
        let footed_in_its_box = PERMISSION.replace(
            "│   3. No, and tell Claude what to do       │",
            "│   3. No, and tell Claude what to do       │\n│ Esc to cancel                             │",
        );
        assert_eq!(
            options_in(&footed_in_its_box)
                .expect("the permission")
                .options
                .len(),
            3
        );
        let answered = format!("{PERMISSION}\n\n────────\n❯ \n────────");
        assert_eq!(options_in(&answered), None, "the prompt box back below it");
        let quoted = "│ > 1. Build │\n│   2. Test  │\n╰────────────╯";
        assert_eq!(options_in(quoted), None, "a quote's > is no cursor");
        let title_in_a_reply = format!(
            "⏺ It said: MCP server \"tickets\" requests your input\n\n MCP server \"tickets\" requests your input\n\n{PERMISSION}"
        );
        assert_eq!(
            options_in(&title_in_a_reply)
                .expect("the permission")
                .options
                .len(),
            3
        );
        let unread_after = format!(
            "{ELICITATION_SCREEN}\n\n MCP server \"tickets\" requests your input\n Name: ____"
        );
        assert_eq!(
            options_in(&unread_after),
            None,
            "the answered one isn't what waits"
        );
        let half_boxed = "1. First item\n│ 2. Example │\n╰────────────╯";
        assert_eq!(
            options_in(half_boxed),
            None,
            "a box around part of the list"
        );
        assert!(footer_shown(reply));
        assert!(!footer_shown(prose));
        let back_at_the_prompt = format!("{ELICITATION_SCREEN}\n\n────────\n❯ \n────────");
        assert_eq!(
            options_in(&back_at_the_prompt),
            None,
            "answered, the prompt box below it"
        );
        let indented = "Do you want to proceed?\n❯ 1. Yes\n  2. No\n   Esc to cancel";
        assert_eq!(
            options_in(indented).expect("a prompt").options[1].detail,
            ""
        );
        assert_eq!(
            options_in("⏺ Next:\n  1. Land it\n  2. Close the issue\n\n❯ \n  ? for shortcuts"),
            None
        );
    }

    const BOX: &str =
        "⏺ Done.\n\n────────\n{}\n────────\n  Opus 5.5 | Context: 10.0% used\n  -- INSERT --";

    fn boxed(lines: &str) -> String {
        BOX.replace("{}", lines)
    }

    #[test]
    fn the_prompt_box_gives_what_is_typed_in_it() {
        let bare = boxed("❯");
        assert_eq!(draft_in(&bare, &bare), None);
        let ruled = boxed("❯ explain this\n  ────────\n  example");
        assert_eq!(
            draft_in(&ruled, &ruled).as_deref(),
            Some("explain this\n────────\nexample")
        );
        let nested = boxed("❯ explain this\n  ────────\n  >");
        assert_eq!(
            draft_in(&nested, &nested).as_deref(),
            Some("explain this\n────────\n>")
        );
        let bar = boxed("❯ │");
        assert_eq!(draft_in(&bar, &bar).as_deref(), Some("│"));
        let quoted = boxed("❯ >");
        assert_eq!(draft_in(&quoted, &quoted).as_deref(), Some(">"));
        let typed = boxed("❯ send that to #stream");
        assert_eq!(
            draft_in(&typed, &typed).as_deref(),
            Some("send that to #stream")
        );
        let two = boxed("❯ first line\n  second line");
        assert_eq!(
            draft_in(&two, &two).as_deref(),
            Some("first line\nsecond line")
        );
        let sided = "╭────╮\n│ > go on   │\n╰────╯\n  ? for shortcuts";
        assert_eq!(draft_in(sided, sided).as_deref(), Some("go on"));
        assert_eq!(draft_rows(sided, sided).unwrap(), ["go on"]);
        // Read to be typed back, a draft keeps its own indentation.
        let code = boxed("❯ def f():\n      return 1\n\n  f()");
        assert_eq!(
            draft_rows(&code, &code).unwrap(),
            ["def f():", "    return 1", "", "f()"]
        );
        assert_eq!(draft_rows(&bare, &bare), None);
        assert!(shows_prompt_box(&bare) && !shows_prompt_box("the reply so far"));
    }

    #[test]
    fn a_dimmed_placeholder_or_suggestion_isnt_a_draft() {
        let shown = boxed("❯ Try \"fix lint errors\"");
        let typed = boxed("❯                     ");
        assert_eq!(draft_in(&shown, &typed), None);
    }

    #[test]
    fn a_question_or_a_screen_without_the_box_has_no_draft() {
        let question = "Do you want to proceed?\n❯ 1. Yes\n  2. No\n\nEsc to cancel";
        assert_eq!(draft_in(question, question), None);
        let asked = "────────\n Allow rm?\n❯ 1. Yes\n  2. No\n────────";
        assert_eq!(draft_in(asked, asked), None);
        assert_eq!(draft_in("$ ls\nfile", "$ ls\nfile"), None);
    }
    #[test]
    fn dialogs_before_a_session_starts_are_read() {
        // Both captured from real tabs.
        let trust = [
            "─".repeat(60).as_str(),
            " Accessing workspace:",
            " /work/new-repo",
            " Quick safety check: Is this a project you created or one you trust?",
            " Claude Code'll be able to read, edit, and execute files here.",
            " Security guide",
            " ❯ No, exit",
            "   Yes, I trust this folder",
            " Enter to confirm · Esc to cancel",
        ]
        .join("\n");
        let found = dialog_in(&trust).unwrap();
        assert_eq!(
            found.question,
            "Quick safety check: Is this a project you created or one you trust? Claude Code'll be able to read, edit, and execute files here. Security guide"
        );
        assert_eq!(
            found
                .options
                .iter()
                .map(|o| o.label.as_str())
                .collect::<Vec<_>>(),
            ["No, exit", "Yes, I trust this folder"]
        );
        assert_eq!(found.cursor, 1);
        let mcp = [
            "  New MCP server found in this project: some-server",
            "  MCP servers may execute code or access system resources. All tool calls require approval.",
            "    Use this MCP server",
            "    Use this and all future MCP servers in this project",
            "  ❯ Continue without using this MCP server",
            "  Enter to confirm · Esc to cancel",
        ]
        .join("\n");
        let found = dialog_in(&mcp).unwrap();
        assert_eq!(
            found
                .options
                .iter()
                .map(|o| o.label.as_str())
                .collect::<Vec<_>>(),
            [
                "Use this MCP server",
                "Use this and all future MCP servers in this project",
                "Continue without using this MCP server"
            ]
        );
        assert_eq!(found.cursor, 3);
        // Not at the bottom of the screen: an old dialog, already answered.
        assert!(dialog_in(&format!("{trust}\n● Working on it\n> next\n✻ Thinking")).is_none());
    }
}
