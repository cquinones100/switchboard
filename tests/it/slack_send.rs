// `switchboard slack-send`: it sends nothing while Settings' `slack_send` is
// off, and nothing of Switchboard's allows it, so Claude Code asks before
// each run.

use crate::common::TestServer;
use std::path::Path;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const RUN: &str = "switchboard slack-send --to #general --file /tmp/message.txt";

#[test]
fn with_the_setting_off_nothing_is_sent_and_it_says_how_to_turn_it_on() {
    let server = TestServer::start();
    let file = server.dir.path().join("message.txt");
    std::fs::write(&file, "hi").unwrap();
    let (code, out, err) = server.run_binary(&[
        "slack-send",
        "--to",
        "#general",
        "--file",
        &file.to_string_lossy(),
    ]);
    assert_ne!(code, 0);
    assert_eq!(out, "");
    assert!(err.contains("switchboard setting slack_send on"), "{err}");
}

/// Whether a `Bash(...)` rule, as Claude Code reads one (`*` any run of
/// characters, a trailing ` *` also the command alone), allows `command`.
fn allows(rule: &str, command: &str) -> bool {
    let Some(inner) = rule.strip_prefix("Bash(").and_then(|r| r.strip_suffix(')')) else {
        return false;
    };
    let inner = inner
        .strip_suffix(":*")
        .map_or(inner.to_string(), |p| format!("{p} *"));
    let pattern = inner
        .split('*')
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(".*");
    regex::Regex::new(&format!("^{pattern}$"))
        .unwrap()
        .is_match(command)
        || inner.strip_suffix(" *").is_some_and(|p| command == p)
}

#[test]
fn no_skill_or_permission_of_switchboards_allows_it() {
    let root = Path::new(ROOT);
    let settings: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("assets/claude-settings.json")).unwrap(),
    )
    .unwrap();
    let mut rules: Vec<(String, String)> = settings
        .pointer("/permissions/allow")
        .and_then(|a| a.as_array())
        .expect("claude-settings.json's allow list")
        .iter()
        .filter_map(|r| Some(("claude-settings.json".into(), r.as_str()?.to_string())))
        .collect();
    assert!(rules.iter().any(|(_, r)| allows(r, "switchboard tabs")));
    for skill in std::fs::read_dir(root.join("assets/skills")).unwrap() {
        let file = skill.unwrap().path().join("SKILL.md");
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let front = text.split("\n---").next().unwrap_or("");
        for line in front.lines() {
            if let Some(rule) = line.trim().strip_prefix("- ") {
                rules.push((file.display().to_string(), rule.trim().to_string()));
            }
        }
    }
    for (whose, rule) in &rules {
        assert!(!allows(rule, RUN), "{whose} allows slack-send: {rule}");
    }
}
