//! Syntax colours for the diff's two sides and the code viewer
//! (`switchboard code`), one highlighter so both colour code alike: in
//! place of the tree-sitter highlighting nvim/diff.lua started for each
//! file, syntect with bat's
//! grammars (the two-face crate), which hold syntect's own and the
//! languages those leave out (TypeScript, TSX, TOML, Dockerfile, Svelte,
//! Vue and more), picked by the file's extension (else its name, else its
//! first line), with syntect's pure-Rust regex engine, so nothing is
//! needed beyond the binary.
//!
//! The colours are the terminal's own: each kind of text takes one of the
//! sixteen ANSI colours, by the roles a base16 scheme gives them, as
//! nvim/colors/ghostty.lua laid Ghostty's palette out as base16 for
//! mini.base16 (comments the bright black, strings green, functions blue,
//! keywords magenta, types yellow, variables and tags red, constants bright
//! red for base16's orange, escapes and regexes cyan), and the rest is left
//! the terminal's text colour. So the code matches the terminal's theme,
//! dark or light, with nothing to choose. Only the text's colour is taken:
//! a background would read as more highlighting in a diff, which paints its
//! own (diffview.lua's `unpainted`). It moved here from the diff
//! (crates/diff/src/highlight.rs) unchanged.
//!
//! It also reads where a file defines a name (`definitions`): the
//! function's, type's, class's, constant's and module's names its grammar
//! marks as such, which the diff's `gd` goes to; the caller keeps them, as
//! it keeps the colours.
//!
//! A file is coloured off the screen's thread, since a long file takes a
//! moment; it shows uncoloured until then. A file too long, or a line too
//! long, isn't coloured past that point, as a grammar can take seconds over
//! a minified line.

use std::ops::Range;
use std::str::FromStr;
use std::sync::LazyLock;

use ratatui::style::Color;
use syntect::easy::HighlightLines;
use syntect::highlighting::{
    Color as SynColor, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

/// Past these, the rest of a file is left uncoloured.
const MAX_LINES: usize = 20_000;
const MAX_LINE_BYTES: usize = 4_000;

/// The scopes each ANSI colour is given, in base16's roles (base16's
/// TextMate scheme): later rules win where two match equally.
const RULES: &[(&str, u8)] = &[
    // base08: variables, tags, deletions.
    (
        "variable, entity.name.tag, markup.deleted, punctuation.definition.variable",
        1,
    ),
    // base09: constants, numbers, attributes.
    (
        "constant, constant.numeric, constant.language, constant.character, \
         entity.other.attribute-name, support.constant",
        9,
    ),
    // base0A: types and classes.
    (
        "entity.name.type, entity.name.class, support.class, support.type, \
         entity.other.inherited-class, markup.bold",
        3,
    ),
    // base0B: strings and insertions.
    (
        "string, constant.other.symbol, markup.inserted, markup.raw",
        2,
    ),
    // base0C: escapes, regexes, the language's own functions.
    (
        "constant.character.escape, string.regexp, support.function",
        6,
    ),
    // base0D: functions, headings, links.
    (
        "entity.name.function, meta.function-call entity.name, \
         variable.function, markup.heading, entity.name.section, \
         markup.underline.link",
        4,
    ),
    // base0E: keywords and storage.
    (
        "keyword, storage, storage.type, storage.modifier, meta.selector, \
         markup.italic, markup.changed",
        5,
    ),
    // base05 again: operators, the text's colour.
    ("keyword.operator", DEFAULT),
    // base03: comments, last so nothing inside one takes another colour.
    ("comment, punctuation.definition.comment", 8),
];

/// What a rule gives for the terminal's own text colour.
const DEFAULT: u8 = u8::MAX;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// A theme whose colours are the terminal's: an ANSI colour's number in
/// red with alpha 0, and the text's own as alpha 1, as bat's `ansi` theme
/// carries them through syntect.
static ANSI: LazyLock<Theme> = LazyLock::new(|| {
    let ansi = |n: u8| {
        if n == DEFAULT {
            TEXT
        } else {
            SynColor {
                r: n,
                g: 0,
                b: 0,
                a: 0,
            }
        }
    };
    Theme {
        settings: ThemeSettings {
            foreground: Some(TEXT),
            ..ThemeSettings::default()
        },
        scopes: RULES
            .iter()
            .filter_map(|(scopes, n)| {
                Some(ThemeItem {
                    scope: ScopeSelectors::from_str(scopes).ok()?,
                    style: StyleModifier {
                        foreground: Some(ansi(*n)),
                        ..StyleModifier::default()
                    },
                })
            })
            .collect(),
        ..Theme::default()
    }
});

/// The terminal's text colour, as `ANSI` carries it.
const TEXT: SynColor = SynColor {
    r: 0,
    g: 0,
    b: 0,
    a: 1,
};

/// A run of a line in one colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hl {
    pub range: Range<usize>,
    pub color: Color,
}

/// The grammar for `path`, by its extension, else its name, else its
/// first line; none for plain text.
fn syntax_of(path: &str, lines: &[String]) -> Option<&'static SyntaxReference> {
    let ext = path.rsplit('/').next()?.rsplit_once('.').map(|(_, e)| e);
    let syntax = ext
        .and_then(|e| SYNTAXES.find_syntax_by_extension(e))
        .or_else(|| {
            let name = path.rsplit('/').next()?;
            SYNTAXES.find_syntax_by_extension(name)
        })
        .or_else(|| SYNTAXES.find_syntax_by_first_line(lines.first()?))?;
    (syntax.name != "Plain Text").then_some(syntax)
}

/// Each line's coloured runs, for the text of `path` (as `sides::lines_of`
/// gives its lines), or `None` for a file no grammar knows.
pub fn highlight(path: &str, lines: &[String]) -> Option<Vec<Vec<Hl>>> {
    let syntax = syntax_of(path, lines)?;
    let mut h = HighlightLines::new(syntax, &ANSI);
    let mut out = Vec::with_capacity(lines.len().min(MAX_LINES));
    for line in lines.iter().take(MAX_LINES) {
        if line.len() > MAX_LINE_BYTES {
            break;
        }
        let with_end = format!("{line}\n");
        let mut runs = Vec::new();
        let Ok(pieces) = h.highlight_line(&with_end, &SYNTAXES) else {
            break;
        };
        let mut at = 0;
        for (style, text) in pieces {
            let end = (at + text.len()).min(line.len());
            let c = style.foreground;
            // The text's own colour is left as it is, uncoloured.
            if end > at && c.a == 0 {
                runs.push(Hl {
                    range: at..end,
                    color: Color::Indexed(c.r),
                });
            }
            at += text.len();
        }
        out.push(runs);
    }
    Some(out)
}

/// The scopes a grammar gives a name where it is defined; a call's name,
/// which some grammars scope as a function's too, and an `impl`'s, are
/// left out.
const DEFINED: &str = "entity.name.function - meta.function-call, \
     entity.name.type, entity.name.class, entity.name.struct, entity.name.enum, \
     entity.name.trait, entity.name.interface, entity.name.union, \
     entity.name.constant, entity.name.namespace, entity.name.module, \
     meta.definition.variable variable.other.constant";

/// A constant's scope, which Rust's grammar gives a constant wherever it
/// is: a definition only after `const` or `static`.
const CONSTANT: &str = "constant.other";

static DEFINED_SCOPES: LazyLock<ScopeSelectors> =
    LazyLock::new(|| ScopeSelectors::from_str(DEFINED).unwrap_or_default());
static CONSTANT_SCOPES: LazyLock<ScopeSelectors> =
    LazyLock::new(|| ScopeSelectors::from_str(CONSTANT).unwrap_or_default());

/// A name a file defines, and where: its line (from 0) and its byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Def {
    pub name: String,
    pub line: usize,
    pub col: usize,
}

/// Each name the text of `path` defines (a function's, a type's, a
/// class's, a constant's or a module's), in the order of its lines; none
/// for a file no grammar knows. As long a read as `highlight`'s, so it is
/// made off the screen's thread too.
pub fn definitions(path: &str, lines: &[String]) -> Vec<Def> {
    let Some(syntax) = syntax_of(path, lines) else {
        return Vec::new();
    };
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut defs: Vec<Def> = Vec::new();
    for (i, line) in lines.iter().enumerate().take(MAX_LINES) {
        if line.len() > MAX_LINE_BYTES {
            break;
        }
        let Ok(ops) = state.parse_line(&format!("{line}\n"), &SYNTAXES) else {
            break;
        };
        let mut at = 0;
        let mut take = |stack: &ScopeStack, from: usize, to: usize| {
            let to = to.min(line.len());
            if from >= to {
                return;
            }
            let scopes = stack.as_slice();
            let before = line[..from].trim_end();
            let a_constant = CONSTANT_SCOPES.does_match(scopes).is_some()
                && (before.ends_with("const")
                    || before.ends_with("static")
                    || before.ends_with("static mut"));
            if DEFINED_SCOPES.does_match(scopes).is_none() && !a_constant {
                return;
            }
            let text = &line[from..to];
            let start = from + (text.len() - text.trim_start().len());
            let name = text.trim();
            let named = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
            if !named {
                return;
            }
            // A name the grammar splits over two pieces is one.
            match defs.last_mut() {
                Some(d) if d.line == i && d.col + d.name.len() == start => d.name.push_str(name),
                _ => defs.push(Def {
                    name: name.to_string(),
                    line: i,
                    col: start,
                }),
            }
        };
        for (pos, op) in ops {
            if pos > at {
                take(&stack, at, pos);
            }
            if stack.apply(&op).is_err() {
                break;
            }
            at = pos;
        }
        take(&stack, at, line.len());
    }
    defs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_language_is_coloured_in_the_terminal_s_own_colours() {
        let lines = vec!["fn main() { let s = \"hi\"; } // done".to_string()];
        let runs = highlight("src/main.rs", &lines).expect("Rust is known");
        let colour_of = |text: &str| {
            let at = lines[0].find(text).unwrap();
            runs[0]
                .iter()
                .find(|h| h.range.contains(&at))
                .map(|h| h.color)
        };
        assert_eq!(colour_of("fn"), Some(Color::Indexed(5)), "{runs:?}");
        assert_eq!(colour_of("main"), Some(Color::Indexed(4)));
        assert_eq!(colour_of("\"hi\""), Some(Color::Indexed(2)));
        assert_eq!(colour_of("// done"), Some(Color::Indexed(8)));
        assert!(
            RULES
                .iter()
                .all(|(s, _)| ScopeSelectors::from_str(s).is_ok()),
            "every rule's scopes read"
        );
        assert!(highlight("notes.unknownext", &["hello".into()]).is_none());
    }

    /// The color of the run holding `text`'s first byte in a one-line file.
    fn color_in(path: &str, line: &str, text: &str) -> Option<Color> {
        let runs = highlight(path, &[line.to_string()])?;
        let at = line.find(text)?;
        runs[0]
            .iter()
            .find(|h| h.range.contains(&at))
            .map(|h| h.color)
    }

    #[test]
    fn typescript_and_tsx_are_colored() {
        let ts = "const n: number = f(\"a\"); // c";
        assert_eq!(color_in("src/a.ts", ts, "const"), Some(Color::Indexed(5)));
        assert_eq!(color_in("src/a.ts", ts, "number"), Some(Color::Indexed(3)));
        assert_eq!(color_in("src/a.ts", ts, "f("), Some(Color::Indexed(4)));
        assert_eq!(color_in("src/a.ts", ts, "\"a\""), Some(Color::Indexed(2)));
        assert_eq!(color_in("src/a.ts", ts, "// c"), Some(Color::Indexed(8)));

        let tsx = "const e = <div className=\"x\">{n}</div>;";
        assert_eq!(color_in("src/a.tsx", tsx, "const"), Some(Color::Indexed(5)));
        assert_eq!(color_in("src/a.tsx", tsx, "div"), Some(Color::Indexed(1)));
        assert_eq!(
            color_in("src/a.tsx", tsx, "className"),
            Some(Color::Indexed(9))
        );
        assert_eq!(color_in("src/a.tsx", tsx, "\"x\""), Some(Color::Indexed(2)));
    }

    #[test]
    fn the_languages_syntect_s_own_set_leaves_out_are_colored() {
        for (path, line, text, color) in [
            ("Cargo.toml", "name = \"x\" # c", "\"x\"", 2),
            ("docker/Dockerfile", "FROM rust:1 AS build", "FROM", 5),
            ("src/A.svelte", "<script>let a = 1;</script>", "let", 5),
            ("src/A.vue", "<template><div>a</div></template>", "div", 1),
            ("src/a.kt", "fun main() { val a = 1 }", "fun", 5),
            ("src/a.swift", "let a = 1", "let", 5),
            ("main.tf", "resource \"a\" \"b\" {}", "resource", 5),
            ("src/a.zig", "const a = 1;", "const", 5),
        ] {
            assert_eq!(
                color_in(path, line, text),
                Some(Color::Indexed(color)),
                "{path}"
            );
        }
    }

    fn names(path: &str, text: &str) -> Vec<(String, usize)> {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        definitions(path, &lines)
            .into_iter()
            .map(|d| (d.name, d.line))
            .collect()
    }

    #[test]
    fn rust_s_definitions_are_read_and_its_calls_are_not() {
        let text = "mod store {}\nstruct Limit { n: u32 }\nenum Kind { A }\ntrait Speak {}\nconst MAX: u32 = 3;\nfn limit(a: u32) -> u32 { other(a) + MAX }\nimpl Limit {}";
        let got = names("src/a.rs", text);
        for want in [
            ("store", 0),
            ("Limit", 1),
            ("Kind", 2),
            ("Speak", 3),
            ("MAX", 4),
            ("limit", 5),
        ] {
            assert!(
                got.contains(&(want.0.to_string(), want.1)),
                "{want:?} in {got:?}"
            );
        }
        assert!(!got.iter().any(|(n, _)| n == "other"), "{got:?}");
        assert!(
            !got.contains(&("MAX".into(), 5)),
            "a constant used defines nothing: {got:?}"
        );
        assert!(
            !got.iter().any(|(_, l)| *l == 6),
            "an impl defines nothing: {got:?}"
        );
    }

    #[test]
    fn typescript_s_definitions_are_read_and_its_calls_are_not() {
        let text = "function limit(a: number) { return other(a); }\nclass Store {}\ninterface Shape {}\ntype Id = string;\nenum Kind { A }\nlimit(2);\nconst MAX = 3;";
        let got = names("src/a.ts", text);
        for want in [
            ("limit", 0),
            ("Store", 1),
            ("Shape", 2),
            ("Id", 3),
            ("Kind", 4),
            ("MAX", 6),
        ] {
            assert!(
                got.contains(&(want.0.to_string(), want.1)),
                "{want:?} in {got:?}"
            );
        }
        assert!(!got.iter().any(|(n, _)| n == "other"), "{got:?}");
        assert!(
            !got.iter().any(|(_, l)| *l == 5),
            "a call defines nothing: {got:?}"
        );
        assert!(names("notes.unknownext", "fn a() {}").is_empty());
    }
}
