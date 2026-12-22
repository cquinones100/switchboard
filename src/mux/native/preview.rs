//! Showing a file in Quick Look, the one place that decides where: the
//! macOS app's own panel over its window while a native client is attached
//! (`ToNative::Preview`, to the one used last), else the desktop's
//! (`platform::preview`). The app is sent the file's path, which it reads
//! itself, being on this computer.
//!
//! On the server it is `show`, from a task of its own, since it waits; a
//! program of its own (Notes, the Markdown views) asks for it with `ask`,
//! the `preview` command.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};

use anyhow::Result;
use tokio::sync::{mpsc, oneshot};

use super::wire::ToNative;
use super::{NativeClients, NativeEvent, latest_app};
use crate::mux::part::Ctx;
use crate::mux::proto::ServerMsg;
use crate::mux::server::{Answer, Event, Reply};
use crate::mux::socket;
use crate::platform;

type ToServer = mpsc::UnboundedSender<Event>;

/// Files to show in the app, and who waits to hear whether one is attached.
pub struct Asked {
    files: Vec<String>,
    took: Sender<bool>,
}

/// Shows a file in the app's Quick Look or, with none attached, the
/// desktop's.
pub(crate) fn show(file: &Path, tx: &ToServer) -> Result<()> {
    if in_app(&[file], tx) {
        return Ok(());
    }
    platform::preview(file)
}

/// Shows files together in the app's Quick Look: whether an app is attached. Waits
/// on the server's task, so never called from it.
pub(crate) fn in_app(files: &[&Path], tx: &ToServer) -> bool {
    let named = files.iter().map(|f| f.to_str().map(str::to_string));
    let Some(files) = named.collect::<Option<Vec<_>>>() else {
        return false;
    };
    let (took, answer) = channel();
    let asked = NativeEvent::Preview(Asked { files, took });
    tx.send(Event::to::<NativeClients>(asked)).is_ok() && answer.recv().unwrap_or(false)
}

/// `show`, from a program of its own: asked of the server in a pane,
/// straight from the desktop outside one or where the server can't.
pub fn ask(file: &Path) -> Result<()> {
    let shown = socket::in_pane()
        && file
            .to_str()
            .is_some_and(|f| socket::ask_ok(&["preview", f]).is_ok());
    if shown {
        return Ok(());
    }
    platform::preview(file)
}

/// `preview <file>`, answered once it shows.
pub(crate) fn command(args: &[String], cwd: &Path, tx: &ToServer, reply: oneshot::Sender<Answer>) {
    let file = match args {
        [file] => crate::mux::commands::resolve(cwd, file),
        _ => PathBuf::new(),
    };
    let tx = tx.clone();
    tokio::task::spawn_blocking(move || {
        let shown = match file.is_file() {
            _ if file.as_os_str().is_empty() => Err("usage: switchboard preview <file>".into()),
            false => Err(format!("preview: no file {}", file.display())),
            true => show(&file, &tx).map_err(|e| format!("{e:#}")),
        };
        let answer = shown.map_or_else(Reply::fail, |()| Reply::ok(""));
        let _ = reply.send(Answer::Reply(answer));
    });
}

impl Asked {
    /// Sent to the native client used last that takes it, if any: an app
    /// from before it would show nothing.
    pub(super) fn send(self, ctx: &dyn Ctx) {
        let said = ServerMsg::Native(ToNative::Preview { files: self.files });
        let sent = latest_app(ctx.clients(), |n| n.quick_look)
            .is_some_and(|app| app.tx.send(said).is_ok());
        let _ = self.took.send(sent);
    }
}
