//! A Claude pane's screen as a remote front-end draws it, and the keys it
//! presses there: the phone app's screen view, for what its reading of
//! prompts and turns (`agent::screen`) doesn't know, a new kind of prompt,
//! a dialog or an MCP server's form. The screen is the pane as `render`
//! draws it at the computer, its colors and the cursor, read at the pane's
//! own size, which nothing here changes; the keys are named as `send-keys`
//! names them (`Escape`, `BTab`, `C-c`), or typed as text. Both are
//! answered in `remote::serve` (`claude-screen`, `claude-keys`), which
//! refuses a pane not running Claude and Settings' `phone_screen` off.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use serde_json::{Value, json};

use crate::mux::input::Key;
use crate::mux::terminal::Colors;

/// A run's look, as bits of `lines`' fourth field.
const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const UNDERLINE: u8 = 4;
const REVERSED: u8 = 8;
const DIM: u8 = 16;

/// A color as `#rrggbb`, or `null` for the terminal's own: one of the
/// sixteen ANSI colors as the terminal's palette has it when it said so
/// (`palette`, OSC 4), else xterm's.
fn color(c: Color, palette: &Colors) -> Value {
    if c == Color::Reset {
        return Value::Null;
    }
    let [r, g, b] = match ansi_index(c).and_then(|i| palette.get(i)) {
        Some(rgb) => [rgb.r, rgb.g, rgb.b],
        None => switchboard_ui::theme::rgb(c),
    };
    json!(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// Which of the palette's sixteen an ANSI color is.
fn ansi_index(c: Color) -> Option<usize> {
    let named = [
        Color::Black,
        Color::Red,
        Color::Green,
        Color::Yellow,
        Color::Blue,
        Color::Magenta,
        Color::Cyan,
        Color::Gray,
        Color::DarkGray,
        Color::LightRed,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightBlue,
        Color::LightMagenta,
        Color::LightCyan,
        Color::White,
    ];
    match c {
        Color::Indexed(n) if n < 16 => Some(usize::from(n)),
        c => named.iter().position(|&n| n == c),
    }
}

fn look(m: Modifier) -> u8 {
    [
        (Modifier::BOLD, BOLD),
        (Modifier::ITALIC, ITALIC),
        (Modifier::UNDERLINED, UNDERLINE),
        (Modifier::REVERSED, REVERSED),
        (Modifier::DIM, DIM),
    ]
    .iter()
    .filter(|(of, _)| m.contains(*of))
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// The screen drawn into `buf` as JSON: its size, the cursor (`[col,
/// row]`, or `null` while hidden), and each row as runs of one look,
/// `[text, fg, bg, look]`, a wide character's blank second half left out,
/// so a run's text is what is drawn and the front-end lays it out in a
/// monospaced font with wide characters taking two columns.
pub fn json_of(buf: &Buffer, cursor: Option<(u16, u16)>, palette: &Colors) -> Value {
    use unicode_width::UnicodeWidthStr;
    let area = buf.area;
    let lines: Vec<Value> = (area.top()..area.bottom())
        .map(|y| {
            let mut runs: Vec<(String, Color, Color, u8)> = Vec::new();
            let mut skip = false;
            for x in area.left()..area.right() {
                let Some(cell) = buf.cell((x, y)) else {
                    continue;
                };
                if std::mem::take(&mut skip) {
                    continue;
                }
                skip = cell.symbol().width() > 1;
                let of = (cell.fg, cell.bg, look(cell.modifier));
                match runs.last_mut() {
                    Some(last) if (last.1, last.2, last.3) == of => last.0.push_str(cell.symbol()),
                    _ => runs.push((cell.symbol().to_string(), of.0, of.1, of.2)),
                }
            }
            // Trailing blanks on the terminal's own background are nothing drawn.
            if let Some(last) = runs.last_mut()
                && last.2 == Color::Reset
                && last.3 & (REVERSED | UNDERLINE) == 0
            {
                last.0.truncate(last.0.trim_end_matches(' ').len());
                if last.0.is_empty() {
                    runs.pop();
                }
            }
            Value::Array(
                runs.into_iter()
                    .map(|(text, fg, bg, bits)| {
                        json!([text, color(fg, palette), color(bg, palette), bits])
                    })
                    .collect(),
            )
        })
        .collect();
    json!({
        "cols": area.width,
        "rows": area.height,
        "cursor": cursor.map(|(x, y)| json!([x - area.x, y - area.y])),
        "lines": lines,
    })
}

/// What `claude-keys` presses: one key by name, or with `-l` text typed as
/// it is, refused when it holds a control character. A word that names no key
/// is refused rather than typed, as `send-keys` would type it, so a
/// mistyped name never lands as text.
pub fn keys_of(words: &[String], text: bool) -> Result<Vec<crate::agent::screen::Press>, String> {
    use crate::agent::screen::Press;
    if text {
        let typed = words.join(" ");
        if typed.is_empty() {
            return Err("nothing to type".into());
        }
        // Text is only text: a control character (Enter, Ctrl-C) is a key,
        // pressed by name, one at a time.
        if typed.chars().any(char::is_control) {
            return Err("text to type can't hold a control character: press it as a key".into());
        }
        return Ok(vec![Press::Text(typed)]);
    }
    // One key an ask, so the check that Claude still runs comes before
    // each: keys after one that ended Claude would reach the shell.
    let [word] = words else {
        return Err("press one key at a time".into());
    };
    Key::parse(word)
        .map(|k| vec![Press::Key(k)])
        .ok_or_else(|| format!("\"{word}\" isn't a key's name"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    #[test]
    fn a_screen_is_its_rows_of_runs_with_the_cursor() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 3));
        buf.set_string(0, 0, "❯ 1. Yes", Style::new().fg(Color::Indexed(4)));
        buf.set_string(2, 1, "No", Style::new().add_modifier(Modifier::BOLD));
        buf.set_string(0, 2, "界x", Style::new());
        let v = json_of(&buf, Some((3, 1)), &Colors::default());
        assert_eq!(
            (v["cols"].as_u64(), v["rows"].as_u64()),
            (Some(10), Some(3))
        );
        assert_eq!(v["cursor"], json!([3, 1]));
        let first = &v["lines"][0][0];
        assert_eq!(first[0], "❯ 1. Yes");
        assert_eq!(first[1], "#0000ee");
        assert_eq!(first[2], Value::Null, "the terminal's own background");
        assert_eq!(v["lines"][1][0], json!(["  ", null, null, 0]));
        assert_eq!(v["lines"][1][1], json!(["No", null, null, BOLD]));
        assert_eq!(
            v["lines"][2][0][0], "界x",
            "a wide character's second half left out, the blanks after it too"
        );
        assert_eq!(
            json_of(&buf, None, &Colors::default())["cursor"],
            Value::Null
        );
        let mut palette = Colors::default();
        palette.ansi[4] = Some(switchboard_ui::terminal::Rgb {
            r: 0x61,
            g: 0xaf,
            b: 0xef,
        });
        assert_eq!(
            json_of(&buf, None, &palette)["lines"][0][0][1],
            "#61afef",
            "the terminal's own blue"
        );
    }

    #[test]
    fn keys_are_named_and_text_typed_as_it_is() {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for key in ["Escape", "C-c", "BTab", "Up"] {
            assert_eq!(keys_of(&words(&[key]), false).unwrap().len(), 1, "{key}");
        }
        assert!(
            keys_of(&words(&["C-c", "Enter"]), false).is_err(),
            "one key an ask"
        );
        assert!(keys_of(&words(&["Upp"]), false).is_err());
        assert!(keys_of(&[], false).is_err());
        assert!(matches!(
            keys_of(&words(&["2"]), true).unwrap().as_slice(),
            [crate::agent::screen::Press::Text(t)] if t == "2"
        ));
        assert!(keys_of(&[], true).is_err());
        assert!(
            keys_of(&words(&["ls\r"]), true).is_err(),
            "Enter is a key, not text"
        );
        assert!(keys_of(&words(&["\u{3}"]), true).is_err());
    }
}
