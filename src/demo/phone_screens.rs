//! The made-up screens of `switchboard phone preview`'s tabs, as
//! `claude-screen` gives a Claude pane's (`remote::screen::json_of`): the
//! form of an MCP server's the phone app can't read, on the tab at
//! `phone::FORM`, which only its screen shows, and Claude Code's prompt box
//! on every other tab.

use serde_json::{Value, json};

/// The places `form_screen`'s form offers.
pub const FORM_PLACES: [&str; 3] = ["staging", "production", "preview"];

/// The screen of the tab at `FORM` as `claude-screen` gives one: an MCP
/// server's form drawn as Claude Code draws it, in its colors, the cursor
/// on `chosen` of `FORM_PLACES` and `typed` in its note, 80 columns
/// across.
pub fn form_screen(chosen: usize, typed: &str) -> Value {
    const DIM: &str = "#8d93a8";
    const ACCENT: &str = "#d97757";
    let run = |text: &str, fg: Option<&str>, look: u8| json!([text, fg, null, look]);
    let mut lines = vec![
        json!([run(" ✻ Claude Code", Some(ACCENT), 1)]),
        json!([]),
        json!([run(
            " The build is ready. deploy-tools asks where it should go.",
            None,
            0
        )]),
        json!([]),
        json!([
            run(" ╭─ deploy-tools ", Some(DIM), 0),
            run("Where should the preview build go?", None, 1)
        ]),
        json!([]),
    ];
    for (i, place) in FORM_PLACES.iter().enumerate() {
        let mark = if i == chosen { " ❯ " } else { "   " };
        let fg = (i == chosen).then_some("#5fd7ff");
        lines.push(json!([run(&format!("{mark}{}. {place}", i + 1), fg, 0)]));
    }
    lines.push(json!([]));
    let note = format!("   Note: {typed}");
    let cursor = json!([crate::ui::draw::width(&note), lines.len()]);
    lines.push(json!([run(&note, None, 0)]));
    lines.push(json!([]));
    lines.push(json!([run(
        " Enter to submit · ↑/↓ to choose · Esc to cancel",
        Some(DIM),
        16
    )]));
    json!({ "cols": 80, "rows": lines.len(), "cursor": cursor, "lines": lines })
}

/// The screen of a made-up tab with nothing on it but Claude Code's prompt
/// box, `typed` in it.
pub fn box_screen(name: &str, typed: &str) -> Value {
    let line = format!(" > {typed}");
    json!({
        "cols": 80,
        "rows": 5,
        "cursor": [crate::ui::draw::width(&line), 2],
        "lines": [
            [[" ✻ Claude Code", "#d97757", null, 1], [format!(" · {name}"), "#8d93a8", null, 0]],
            [],
            [[line, null, null, 0]],
            [],
            [[" ? for shortcuts", "#8d93a8", null, 16]],
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_has_its_cursor_after_the_note_typed() {
        let form = form_screen(1, "hi");
        assert_eq!(form["lines"][7][0][0], " ❯ 2. production");
        assert_eq!(form["cursor"], json!([11, 10]));
        assert_eq!(box_screen("x", "ab")["cursor"], json!([5, 2]));
    }
}
