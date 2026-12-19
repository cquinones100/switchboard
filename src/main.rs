//! `switchboard`: every program Switchboard has, in one binary. Run as
//! `switchboard <command>`, or through a link named after the command (a
//! `wt-jump` linked to the binary), it runs that command; alone, it starts
//! the workspace or attaches to it. Under any name that isn't a command's,
//! it is `switchboard`: install.sh and `switchboard update` run a new
//! binary once under a temporary name before putting it in place. Run as
//! `cargo`, `npm` or `pnpm`, it is the stand-in for that program every pane
//! finds first on its PATH (src/cmd/slot.rs).

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().map(|a| a.to_string_lossy().into_owned());
    let argv0 = args.next().unwrap_or_default();
    let called = Path::new(&argv0)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let rest: Vec<String> = args.collect();
    // A link named after a command runs it; any other name is switchboard.
    let link = called != "switchboard" && switchboard::cmd::is_command(&called);
    let command = if link {
        Some(called.as_str())
    } else {
        rest.first().map(String::as_str)
    };
    // A command that prints, piped into something that stops reading
    // (`| head`), ends quietly as other programs do, rather than panicking
    // on the broken pipe Rust's ignored SIGPIPE turns into an error. Not the
    // server, the attached client, a hook, the phone app or the browser
    // view, which must outlive a peer gone: a phone drops its connections
    // all the time, a TLS write to a reset socket would otherwise end the
    // app, and the browser view writes its frames to a server that may have
    // just restarted.
    if !matches!(
        command,
        None | Some("server" | "hook" | "phone" | "browse-view" | "-s")
    ) {
        // SAFETY: setting a signal's disposition back to its default.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
    }
    // This computer's settings carried into its own file before anything
    // reads them, in every process of a build installed before the server
    // restarts on it, the stand-ins below among them.
    // Quietly: a hook prints nothing, and the server says why as it starts.
    let _ = switchboard::settings::carry_over();
    // The `cargo`, `npm` and `pnpm` first on a pane's PATH: the real one,
    // through the queue for heavy work when the work is.
    if switchboard::cmd::slot::STAND_INS.contains(&called.as_str()) {
        return switchboard::cmd::slot::stand_in(&called, rest);
    }
    if !link {
        let mut rest = rest.into_iter();
        let name = rest.next();
        // `switchboard -s <session>` is the workspace too.
        match name.as_deref() {
            Some("-s") => switchboard::cmd::run(
                None,
                std::iter::once("-s".to_string()).chain(rest).collect(),
            ),
            _ => switchboard::cmd::run(name.as_deref(), rest.collect()),
        }
    } else {
        switchboard::cmd::run(Some(&called), rest)
    }
}
