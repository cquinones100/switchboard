//! `switchboard hook <event>`: what Claude Code's hooks run, with the hook's
//! JSON on stdin (tmux/agent-state.sh's `set` and `notification`). In a pane
//! it hands the event to the server, which marks the pane; outside one it
//! follows a conversation moved into the background back to its tab.
//!
//! Claude Code waits on its hooks, runs them before and after every tool
//! call (the plugin sends those from its hooks module over HTTP instead,
//! src/setup/agent.js and src/agent/http.rs, and runs this only when the
//! server doesn't answer that way), and adds some hooks' output to the conversation, so it prints
//! nothing, waits at most a second on a server that doesn't answer, and
//! always exits 0: no server, a pane the server doesn't know, JSON that
//! can't be read, even a panic, and Claude goes on as if nothing had run.
//! The one exception is autopilot's hands-free mode (src/agent/hands_free.rs):
//! for PreToolUse and Stop in a pane, the server may answer with a JSON
//! object for Claude Code to read (a question denied, a stop blocked), which
//! is printed as it came; any other answer prints nothing. The landing's push
//! in a tab of autopilot's that doesn't land without asking is answered too
//! (an ask), in a pane or in a conversation moved into the background.

use std::io::{Read, Write};
use std::process::ExitCode;

use serde_json::{Map, Value};

use super::sessions;
use crate::mux::socket;

/// `switchboard hook <event>`.
pub fn main(args: Vec<String>) -> ExitCode {
    // A panic's message would reach the conversation; the default hook
    // printing it is the only output this could make.
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(|| run(&args));
    ExitCode::SUCCESS
}

fn run(args: &[String]) {
    let input = read_input();
    let payload = serde_json::from_slice::<Value>(&input)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Map::new()));
    let event = args
        .first()
        .filter(|e| !e.is_empty())
        .cloned()
        .or_else(|| text(&payload, "hook_event_name"))
        .unwrap_or_default();
    if event.is_empty() {
        return;
    }
    // The queue's stand-ins first on the PATH of Claude's commands, in
    // every session, headless ones too (src/cmd/slot.rs).
    if event == "SessionStart" {
        crate::cmd::claude_context::stand_ins_first();
    }
    let pane = std::env::var("SWITCHBOARD_PANE")
        .ok()
        .filter(|p| !p.is_empty());
    let Some(routed) = route(&event, &payload, pane.as_deref()) else {
        return;
    };
    let answer = socket::ask_quiet(routed.command, pane, Some(input))
        .filter(|_| routed.answers)
        .and_then(|(code, out, _)| (code == 0).then(|| answer_json(&out)).flatten());
    if let Some(json) = answer {
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(json.as_bytes());
        let _ = stdout.flush();
    }
}

/// Where a hook's event goes: the server command that marks it, and
/// whether the server's answer is one for Claude Code to read.
pub struct Routed {
    pub command: Vec<String>,
    pub answers: bool,
}

/// What `switchboard hook` does with an event before it asks the server,
/// shared with the hooks module's requests (src/agent/http.rs): nothing for
/// a headless session or a conversation in the background with no tab,
/// and the command to send. It reads the sessions' files,
/// so the server runs it off its task.
pub fn route(event: &str, payload: &Value, pane: Option<&str>) -> Option<Routed> {
    let session = text(payload, "session_id").unwrap_or_default();
    // A headless Claude (a review loop's `claude -p`) inherits the tab's
    // SWITCHBOARD_PANE and runs these hooks too; its turns are not the tab's,
    // so they mark nothing.
    let files = if session.is_empty() {
        Vec::new()
    } else {
        sessions::read_all(&sessions::sessions_dir())
    };
    if sessions::is_headless(&files, &session) {
        return None;
    }
    // A conversation moved into the background is answered PreToolUse too,
    // for the landing's push after a yes (`ask_push`), which the server asks
    // wherever the conversation runs; the hands-free answers stay a pane's.
    let answers = event == "PreToolUse" || (pane.is_some() && event == "Stop");
    let mut command = vec!["hook".to_string(), event.to_string()];
    if pane.is_none() {
        // A conversation moved into the background runs in a job with no
        // pane of its own, while the tab it came from keeps a parked Claude
        // whose session names the job. Its hooks are marked on that tab, so
        // the tab shows what the conversation is doing rather than idle.
        let pids = sessions::parked_chain(&files, &session);
        if pids.is_empty() {
            return None;
        }
        let list: Vec<String> = pids.iter().map(u32::to_string).collect();
        command.push("--parked".into());
        command.push(list.join(","));
    }
    Some(Routed { command, answers })
}

/// The server's answer to a hook, when it is a JSON object, the only kind
/// Claude Code reads from a hook; anything else is no answer.
pub fn answer_json(out: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(out).ok()?.trim();
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
        .map(|_| text.to_string())
}

/// The hook's JSON: stdin when it is a pipe, a socket (as Claude Code gives
/// it) or a file. One run by hand at a terminal reads nothing, rather than
/// waiting for input that won't come.
fn read_input() -> Vec<u8> {
    let mut input = Vec::new();
    if socket::stdin_is_data() {
        let _ = std::io::stdin().lock().read_to_end(&mut input);
    }
    input
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_json_object_is_passed_on_to_claude_code() {
        assert_eq!(
            answer_json(b"{\"decision\":\"block\"}\n").as_deref(),
            Some("{\"decision\":\"block\"}")
        );
        assert_eq!(answer_json(b""), None);
        assert_eq!(answer_json(b"[1]"), None);
        assert_eq!(answer_json(b"not json"), None);
    }
}
