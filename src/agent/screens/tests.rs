//! Claude Code's question and permission prompts as each version drew
//! them, recorded from its screen into the folder named for that version,
//! and what reading each one gives: its options, steps and review, and the
//! keys its answers press. Every version with screens here stays read: a
//! new layout gets a folder of its own beside these, never in place of one.

use super::*;

/// A recorded screen, by its version's folder and its name.
fn screen(version: &str, name: &str) -> String {
    let path = format!(
        "{}/src/agent/screens/claude-code-{version}/{name}.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn read(version: &str, name: &str) -> Prompt {
    options_in(&screen(version, name)).unwrap_or_else(|| panic!("{version} {name}: no prompt"))
}

fn labels(found: &Prompt) -> Vec<&str> {
    found.options.iter().map(|o| o.label.as_str()).collect()
}

fn ticked(found: &Prompt) -> Vec<u32> {
    found
        .options
        .iter()
        .filter(|o| o.checked == Some(true))
        .map(|o| o.n)
        .collect()
}

/// Each step as its name, whether it is answered, and whether it is Submit.
fn steps(found: &Prompt) -> Vec<(&str, bool, bool)> {
    found
        .steps
        .iter()
        .map(|s| (s.name.as_str(), s.answered, s.submit))
        .collect()
}

fn review(found: &Prompt) -> Vec<(&str, Option<&str>, Option<usize>)> {
    found
        .review
        .iter()
        .map(|r| (r.question.as_str(), r.answer.as_deref(), r.step))
        .collect()
}

fn key(code: KeyCode) -> Press {
    Press::Key(Key::new(code, Mods::NONE))
}

fn text(t: &str) -> Press {
    Press::Text(t.into())
}

fn downs_then_enter(n: usize) -> Vec<Press> {
    let mut out = vec![key(KeyCode::Down); n];
    out.push(key(KeyCode::Enter));
    out
}

/// The versions whose question prompts are recorded.
const VERSIONS: [&str; 2] = ["2.1.335", "2.1.341"];

#[test]
fn every_recorded_screen_is_read_as_a_prompt() {
    for version in VERSIONS {
        let dir = format!(
            "{}/src/agent/screens/claude-code-{version}",
            env!("CARGO_MANIFEST_DIR")
        );
        let names: Vec<String> = std::fs::read_dir(&dir)
            .expect("the version's screens")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert!(names.len() >= 4, "{dir}");
        for name in names {
            let found = read(version, name.trim_end_matches(".txt"));
            assert!(found.options.len() >= 2, "{version} {name}");
            assert!(!found.cut, "{version} {name}");
            assert!(
                !found.question.contains("Ask"),
                "{version} {name}: {}",
                found.question
            );
        }
    }
}

#[test]
fn a_single_select_question_on_2_1_341() {
    let found = read("2.1.341", "single-select");
    assert_eq!(found.question, "Which layout should the settings page use?");
    assert_eq!(
        labels(&found),
        ["Sidebar", "Top bar", "Single page", "Type something else"]
    );
    assert_eq!(found.options[0].detail, "Sections listed down the left");
    assert!(!found.multi);
    assert_eq!(
        found.free,
        Some(4),
        "its last option, with no rule above it"
    );
    assert_eq!(found.cursor, Some(Cursor::Option(1)));
    assert!(
        found.steps.is_empty(),
        "one question chosen at once has no Submit step"
    );
    let two = answer_for(&found, "2").expect("an answer");
    assert_eq!(presses(&found, &two), [text("2")]);
    let own = answer_for(&found, "Tabs down the side").expect("an answer");
    assert_eq!(
        presses(&found, &own),
        [
            text("4"),
            Press::Paste("Tabs down the side".into()),
            Press::Settle,
            key(KeyCode::Enter)
        ]
    );
}

#[test]
fn one_multi_select_question_ticks_each_option_then_submits() {
    for version in VERSIONS {
        let found = read(version, "multi-select");
        assert!(found.multi, "{version}");
        assert_eq!(
            found.question,
            "Which colors should the picker offer first?"
        );
        assert_eq!(found.free, Some(4), "{version}");
        assert_eq!(
            found.options[3].detail, "",
            "{version}: the Submit row is no option's"
        );
        assert_eq!(found.cursor, Some(Cursor::Option(1)), "{version}");
        if version == "2.1.335" {
            assert_eq!(
                steps(&found),
                [("Colors", false, false), ("Submit", false, true)],
                "← and → step to its Submit step"
            );
            assert_eq!(found.shown, Some(0));
        } else {
            assert!(
                found.steps.is_empty(),
                "its Submit row moves on, never ← or →"
            );
        }
        let both = answer_for(&found, "1 2").expect("an answer");
        assert_eq!(
            presses(&found, &both),
            [text("1"), Press::Settle, text("2")],
            "{version}: each number lands before the next, or none ticks"
        );
        assert_eq!(
            presses(&found, &Answer::Submit),
            downs_then_enter(4),
            "{version}: down past the four options to Submit"
        );
    }
    let toggled = read("2.1.341", "multi-select-toggled");
    assert_eq!(ticked(&toggled), [2, 3]);
    let on_submit = read("2.1.341", "multi-select-on-submit");
    assert_eq!(on_submit.cursor, Some(Cursor::Submit));
    assert_eq!(presses(&on_submit, &Answer::Submit), downs_then_enter(0));
    let toggled = read("2.1.335", "multi-select-toggled");
    assert_eq!(ticked(&toggled), [2]);
    assert_eq!(steps(&toggled)[0], ("Colors", true, false));
}

#[test]
fn one_multi_select_questions_submit_step_shows_its_answer() {
    let found = read("2.1.335", "multi-select-submit");
    assert_eq!(labels(&found), ["Submit answers", "Cancel"]);
    assert_eq!(
        steps(&found),
        [("Colors", true, false), ("Submit", false, true)]
    );
    assert_eq!(found.shown, Some(1), "Submit's step, from its options");
    assert_eq!(
        review(&found),
        [(
            "Which colors should the picker offer first?",
            Some("Blue"),
            Some(0)
        )]
    );
    let unanswered = read("2.1.341", "multi-select-submit-unanswered");
    assert_eq!(labels(&unanswered), ["Submit answers", "Cancel"]);
    assert_eq!(
        steps(&unanswered),
        [("Apply", false, false), ("Submit", false, true)]
    );
    assert_eq!(unanswered.shown, Some(1));
    assert_eq!(review(&unanswered), [("Apply", None, Some(0))]);
    let submit = answer_for(&unanswered, "1").expect("an answer");
    assert_eq!(presses(&unanswered, &submit), [text("1")]);
    assert_eq!(
        step_presses(&unanswered, &StepTo::Back),
        Ok((vec![key(KeyCode::Left)], "Stepped to Apply".into()))
    );
}

#[test]
fn each_step_of_two_questions_is_read() {
    for version in VERSIONS {
        let first = read(version, "two-questions-first");
        assert!(first.multi, "{version}");
        assert_eq!(
            first.question,
            "Which colors should the picker offer first?"
        );
        let names: Vec<&str> = first.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Colors", "Size", "Submit"], "{version}");
        assert_eq!(first.shown, None, "{version}: the line's cells tell");
        assert_eq!(
            presses(&first, &Answer::Submit),
            downs_then_enter(4),
            "{version}: down to Next"
        );
        let second = read(version, "two-questions-second");
        assert!(!second.multi, "{version}");
        assert_eq!(second.question, "Which size should it open at?");
        assert_eq!(labels(&second)[..2], ["Compact", "Roomy"], "{version}");
        assert_eq!(steps(&second)[0], ("Colors", true, false), "{version}");
        assert_eq!(steps(&second)[1], ("Size", false, false), "{version}");
        assert_eq!(
            presses(&second, &Answer::Choose(second.options[1].clone())),
            [text("2")]
        );
    }
    assert_eq!(read("2.1.341", "two-questions-first").free, Some(4));
    assert_eq!(read("2.1.341", "two-questions-second").free, Some(3));
}

#[test]
fn two_questions_submit_step_reviews_each_and_one_left_unanswered() {
    let colors = |v: &str| {
        if v == "2.1.335" {
            "Which colors should the picker offer first?".to_string()
        } else {
            "Colors".to_string()
        }
    };
    let size = |v: &str| {
        if v == "2.1.335" {
            "Which size should it open at?".to_string()
        } else {
            "Size".to_string()
        }
    };
    for version in VERSIONS {
        let answered = read(version, "two-questions-submit-answered");
        assert_eq!(labels(&answered), ["Submit answers", "Cancel"], "{version}");
        assert_eq!(answered.shown, Some(2), "{version}");
        assert_eq!(
            review(&answered),
            [
                (colors(version).as_str(), Some("Blue"), Some(0)),
                (size(version).as_str(), Some("Roomy"), Some(1)),
            ],
            "{version}"
        );
        let unanswered = read(version, "two-questions-submit-unanswered");
        assert_eq!(
            review(&unanswered),
            [
                (colors(version).as_str(), Some("Blue"), Some(0)),
                ("Size", None, Some(1)),
            ],
            "{version}"
        );
        assert_eq!(
            steps(&unanswered),
            [
                ("Colors", true, false),
                ("Size", false, false),
                ("Submit", false, true)
            ],
            "{version}"
        );
    }
}

#[test]
fn a_permission_prompt_a_rule_made_ask_on_2_1_355() {
    let shown = screen("2.1.355", "permission-rule-override");
    assert!(footer_shown(&shown));
    let found = read("2.1.355", "permission-rule-override");
    assert_eq!(
        found.question,
        "Bash command\nnode scripts/publish.js --dry-run\nCheck what publishing would send\n\
         Rule Bash(node scripts/publish.js *) from project settings overrides auto mode.\n\
         Do you want to proceed?"
    );
    assert_eq!(labels(&found), ["Yes", "No"]);
    assert_eq!(found.options[1].detail, "", "the footer is no part of No");
    assert!(!found.multi);
    assert_eq!(found.free, None);
    let yes = answer_for(&found, "1").expect("an answer");
    assert_eq!(presses(&found, &yes), [text("1")]);
}

#[test]
fn a_long_command_is_whole_in_a_permission_prompts_question() {
    let shown = screen("2.1.355", "permission-rule-override");
    let command = "node scripts/publish.js --dry-run";
    let script: Vec<String> = (1..=20).map(|n| format!("   step {n}")).collect();
    let long = format!(
        "{command} <<'EOF'\n   ---\n   ────────\n   ❯ ls\n   echo \"┌ Build\"; rm out\n   again\n   again\n   1. First\n{}\n   ☐ Write the docs\n   Ask · Layout\n   EOF",
        script.join("\n")
    );
    let ask = |command: &str| {
        let screen = shown.replace("node scripts/publish.js --dry-run", command);
        options_in(&screen).expect("a prompt").question
    };
    let drawn: Vec<&str> = long.lines().map(str::trim).collect();
    assert_eq!(
        ask(&long),
        format!(
            "Bash command\n{}\nCheck what publishing would send\n\
             Rule Bash(node scripts/publish.js *) from project settings overrides auto mode.\n\
             Do you want to proceed?",
            drawn.join("\n")
        )
    );
    // An earlier prompt's rule, the transcript under it, isn't this one's.
    let unruled: String = shown.lines().skip(1).map(|l| format!("{l}\n")).collect();
    for mark in ["⏺", "●"] {
        let after = format!("────────\n{mark} Checking the script.\n{unruled}");
        assert_eq!(
            options_in(&after).expect("a prompt").question,
            "Check what publishing would send \
             Rule Bash(node scripts/publish.js *) from project settings overrides auto mode. \
             Do you want to proceed?",
            "{mark}"
        );
    }
}

#[test]
fn every_versions_footers_are_read() {
    for footer in [
        "Enter to select · ↑/↓ to navigate · Esc to cancel",
        "Enter to select · Tab/Arrow keys to navigate · Esc to cancel",
        "  ↑/↓ to navigate · ←/→ to switch · space to toggle · esc to cancel",
        "  ↑/↓ to navigate · ← to go back · enter to select · esc to cancel",
        "  ↑/↓ to navigate · enter to confirm · esc to cancel",
        " tab to amend · ctrl+x r to report unwanted prompt · esc to cancel",
        " Tab to amend · Esc to cancel · ctrl+e to explain",
    ] {
        assert!(FOOTER.is_match(footer), "{footer}");
    }
    for reply in [
        "Enter to select the option you want, then run it",
        "  Add a test to cover it",
        "  tab to amend · ctrl+x r to report unwanted prompt",
        "  Press tab to amend, or esc to cancel",
        "  Use the menu · then press esc to cancel",
    ] {
        assert!(!FOOTER.is_match(reply), "{reply}");
    }
}

/// The line of names as 2.1.341 draws it, the step at `lit` reversed.
#[test]
fn the_step_shown_on_2_1_341_is_read_from_its_reversed_cell() {
    use ratatui::style::{Modifier, Style};
    let mut found = read("2.1.341", "two-questions-second");
    let lit = Style::new().add_modifier(Modifier::REVERSED);
    let row = vec![
        Span::raw("  Ask "),
        Span::raw(" Colors ✔  "),
        Span::styled(" Size ", lit),
        Span::raw("  Submit"),
    ];
    read_shown(&mut found, &[row]);
    assert_eq!(found.shown, Some(1));
}

#[test]
fn enter_follows_words_only_where_they_are_taken() {
    let holds =
        |screen: &str, typed: &str| enter_would_choose(options_in(screen).as_ref(), screen, typed);
    let permission = screen("2.1.355", "permission-rule-override");
    assert!(holds(&permission, "2"));
    assert!(holds(&permission, "no, use staging"), "it would say Yes");
    let question = screen("2.1.341", "single-select");
    assert!(holds(&question, "neither"), "on its first option");
    let on_its_own_words = question
        .replace("❯ 1.", "  1.")
        .replace("  4. Type", "❯ 4. Type");
    assert!(!holds(&on_its_own_words, "neither"), "taken as the answer");
    assert!(holds(&on_its_own_words, "2"));
    let mut previewed = options_in(&question).unwrap();
    previewed.preview = true;
    let previews = |typed: &str| enter_would_choose(Some(&previewed), &question, typed);
    assert!(!previews("2"), "the number only moves to it");
    assert!(previews("9"), "none of its options");
    assert!(previews("neither"));
    let trust = "Do you trust this folder?\n\n ❯ Yes, proceed\n   No, exit\n\n Enter to confirm · Esc to exit\n";
    assert!(dialog_in(trust).is_some());
    assert!(holds(trust, "no"));
    for footer in [
        "Enter to select · ↑/↓ to navigate · Esc to cancel",
        "↑/↓ to navigate · enter to confirm · esc to cancel",
    ] {
        let unread = format!("Pick one\n\n ❯ Yes, proceed\n   No, exit\n\n {footer}\n");
        assert!(options_in(&unread).is_none());
        assert!(holds(&unread, "no"), "{footer}");
    }
    assert!(!holds("❯ \n", "how we looking"));
}

#[test]
fn a_command_whose_top_is_out_of_what_was_read_is_said_to_be_cut() {
    let lines: Vec<String> = (1..=40).map(|n| format!("   echo line {n}")).collect();
    let foot = " Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel · Tab to amend\n";
    let whole = format!(
        "{}\n Bash command\n\n{}\n\n{foot}",
        "─".repeat(60),
        lines.join("\n")
    );
    let found = options_in(&whole).unwrap();
    assert!(!found.cut && found.question.contains("echo line 1\n"));
    let cut = format!("{}\n\n{foot}", lines[20..].join("\n"));
    let found = options_in(&cut).unwrap();
    assert!(found.cut && found.question.contains("echo line 40"));
    for last in ["2. foo", "---", "☐ later"] {
        let cut = format!("{}\n   {last}\n   EOF\n\n{foot}", lines[20..].join("\n"));
        assert!(options_in(&cut).is_none_or(|p| p.cut), "{last}");
    }
}

#[test]
fn a_numbered_menu_is_told_from_the_prompt_box() {
    for (version, name) in [
        ("2.1.335", "multi-select"),
        ("2.1.341", "single-select"),
        ("2.1.341", "two-questions-submit-answered"),
        ("2.1.355", "permission-rule-override"),
    ] {
        assert!(numbered_menu_shown(&screen(version, name)), "{name}");
    }
    let picker = "Select a model\n\n  1. Fast\n❯ 2. Careful ✔\n\nPress a number\n";
    assert!(options_in(picker).is_none(), "a menu that isn't read");
    assert!(numbered_menu_shown(picker));
    let rule = "─".repeat(20);
    let at_its_box = |typed: &str| {
        format!(
            "⏺ Two ways:\n  1. Fast\n  2. Careful\n\n{rule}\n❯ {typed}\n{rule}\n  ? for shortcuts\n"
        )
    };
    assert!(!numbered_menu_shown(&at_its_box("")), "a list in a reply");
    assert!(!numbered_menu_shown(&at_its_box("1. a draft")));
}
