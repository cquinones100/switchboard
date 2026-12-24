//! What the server's commands on a Claude pane and the frontends that run
//! the same actions (src/mux/frontends, the macOS app's notifications) say
//! to `remote::serve` alike: how an answer or a message goes (`How`), and
//! which tab `claude-tab` opened (`Opened`).

/// What may be done beyond the plain answer or message: who asked, for
/// the server's log (`-s`); the prompt it is meant for (`-h`, the prompt's
/// id), refused when another shows; in place of a reply, a step over a
/// prompt of several questions (`-g`: `back`, `forward` or a step's
/// name); a dialog before the session starts answered (`-d`); a message
/// typed after a draft left in the prompt box (`-a`).
#[derive(Clone, Copy, Debug, Default)]
pub struct How<'a> {
    pub from: Option<&'a str>,
    pub expect: Option<&'a str>,
    pub step: Option<&'a str>,
    pub dialog: bool,
    pub after_draft: bool,
}

/// The option a tab's Claude pane is recorded in, as `claude-tab` opens
/// one.
pub const CLAUDE_PANE: &str = "@claude_pane";

/// A tab `claude-tab` opened: its id, its pane's, and where, in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub tab: String,
    pub pane: String,
    pub said: String,
}

/// `claude-tab`'s answer, `<tab>\t<pane>\t<where>`.
pub fn opened_of(out: &str) -> Option<Opened> {
    let mut parts = out.trim_end_matches('\n').splitn(3, '\t');
    let (tab, pane) = (parts.next()?, parts.next()?);
    Some(Opened {
        tab: tab.to_string(),
        pane: pane.to_string(),
        said: parts.next().unwrap_or("").to_string(),
    })
}
