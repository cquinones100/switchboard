//! M-g, "Show this tab's pictures and move into them" (UX 2.0 boards 170,
//! 221 and 272): the pictures beside the pane chosen or their keys given back,
//! and the files `switchboard look` showed in a tab kept as its
//! `@tab_looks` option (`pictures::keep`) and brought back once they have
//! closed, in place of what the side panel shows; and the copies the
//! desktop's viewer opens, named after the tab (`open_titled`). A module
//! of the overlays' `serve.rs`, whose private helpers (`look_spare`,
//! `untrusted`, `pictures_took_keys`) it shares.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::*;
use crate::mux::header::Button;
use crate::mux::keys::Action;
use crate::mux::server::Client;

/// How long a copy opened in the desktop's viewer is kept.
const KEEP_COPIES: Duration = Duration::from_secs(24 * 60 * 60);

/// What M-g says with no picture kept for the tab in front.
const NONE_KEPT: &str = "No pictures shown in this tab yet.";

/// What M-g says with no spare columns beside the tab's pane.
const NO_ROOM: &str =
    "No room beside the pane for its pictures: make it narrower or close the split.";

/// What M-g says when the pictures can't go beside the pane: `NO_ROOM`
/// where the pane leaves none, else `look_spare`'s own reason.
pub(super) fn not_here(why: &str) -> String {
    if why == NO_SIDE_PANEL {
        return NO_ROOM.to_string();
    }
    format!("Can't show this tab's pictures: {why}.")
}

/// Whether a box is one about the tab drawn in the side panel (UX 2.0
/// board 111), rather than in the middle of the screen.
fn is_in_side_panel(layer: &Layer) -> bool {
    let as_a_pane = |d: &draw::Drawn| d.header_end.is_some();
    layer.about.is_some() && layer.overlay.drawn().is_some_and(as_a_pane)
}

/// Whether spare columns have the room pictures need.
pub(super) fn holds_pictures(room: &Rect) -> bool {
    room.width >= pictures::LEAST_COLS && room.height >= pictures::LEAST_HEIGHT
}

/// Whether a frame to a native client holds a file.
pub(super) fn holds(file: &Path) -> bool {
    std::fs::metadata(file).is_ok_and(|m| m.len() <= crate::mux::native::MOST_FILE)
}

/// Reads a file to show beside a pane: a picture, or for a native client a
/// PDF a frame to it holds. None for what is opened outside: a picture too
/// where the server's images aren't drawn (`draws`).
pub(super) fn read(file: &Path, kind: Kind, native: bool, draws: bool) -> Option<pictures::Shown> {
    let (img, pdf) = match kind {
        Kind::Picture if draws => (picture::decode(file).ok()?, None),
        Kind::Pdf if native && holds(file) => {
            let bytes = std::fs::read(file).ok()?;
            (image::RgbaImage::new(1, 1), Some(bytes.into()))
        }
        _ => return None,
    };
    let title = file.file_name().unwrap_or_default().to_string_lossy();
    Some(pictures::Shown {
        title: title.into_owned(),
        file: file.to_path_buf(),
        img,
        pdf,
    })
}

/// Opens files a tab shows in the desktop's viewer, which titles its
/// window with the file's name, each as a copy named `tab-<n> <file name>`
/// (`titled_copy`); the file itself where no numbered tab shows it or no
/// copy can be made. Those said to be for Quick Look open together in the
/// macOS app's while it is attached. Reads and writes files, so from a task
/// of its own.
pub(super) fn open_titled(
    files: &[(PathBuf, bool)],
    number: usize,
    tx: &Answers,
    client: Option<ClientId>,
) {
    let dir = crate::paths::cache_dir().join("look");
    let titled = |file: &PathBuf| {
        let copy = (number > 0).then(|| titled_copy(&dir, file, number, SystemTime::now()).ok());
        copy.flatten().unwrap_or_else(|| file.clone())
    };
    let files: Vec<(PathBuf, bool)> = files.iter().map(|(f, q)| (titled(f), *q)).collect();
    let quick: Vec<&Path> = files
        .iter()
        .filter(|(_, is_for_quick_look)| *is_for_quick_look)
        .map(|(f, _)| f.as_path())
        .collect();
    let in_app = !quick.is_empty() && crate::mux::native::preview::in_app(&quick, tx.queue());
    for (file, is_for_quick_look) in &files {
        if !(in_app && *is_for_quick_look) {
            open_file(file, tx, client);
        }
    }
}

/// Copies `file` into `dir` as `tab-<n> <file name>`, removing the copies
/// made more than `KEEP_COPIES` before `now`. Each file's copy is in a
/// folder of its own, named after the file's path, so two of one name shown
/// together don't take each other's place. A copy is read-only, so what you
/// mark up in the viewer is saved somewhere of yours, never into a copy that
/// is replaced or removed.
fn titled_copy(
    dir: &Path,
    file: &Path,
    number: usize,
    now: SystemTime,
) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    remove_old_copies(dir, now);
    let mut hash = DefaultHasher::new();
    file.hash(&mut hash);
    let own = dir.join(format!("{:016x}", hash.finish()));
    make_private(dir)?;
    make_private(&own)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let copy = own.join(pictures::titled(number, &name));
    // Renamed into place, so one the viewer still has open is never cut
    // short, and one that can't be written over (read-only) is replaced.
    let part = own.join(format!(".{}.part", crate::util::now_ms()));
    let made = std::fs::copy(file, &part)
        // A copy may keep the file's own time, which says nothing of its age here.
        .and_then(|_| std::fs::File::open(&part)?.set_modified(now))
        .and_then(|()| std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o400)))
        .and_then(|()| std::fs::rename(&part, &copy));
    if let Err(e) = made {
        let _ = std::fs::remove_file(&part);
        // Refused while it holds an earlier copy.
        let _ = std::fs::remove_dir(&own);
        return Err(e);
    }
    Ok(copy)
}

/// A folder only you can read, as the files copied into it may be.
fn make_private(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// Removes the copies in `dir` made more than `KEEP_COPIES` before `now`,
/// and the folder of each once it is empty.
fn remove_old_copies(dir: &Path, now: SystemTime) {
    let files_of = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    for own in files_of(dir) {
        for copy in files_of(&own.path()) {
            let old = copy
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|made| now.duration_since(made).ok())
                .is_some_and(|age| age > KEEP_COPIES);
            if old && std::fs::remove_file(copy.path()).is_ok() {
                // Refused while it holds another.
                let _ = std::fs::remove_dir(own.path());
            }
        }
    }
}

impl Server {
    /// M-g, "Show this tab's pictures and move into them" (UX 2.0 boards
    /// 170, 221 and 272): pictures holding the keys give them back, as Esc does;
    /// pictures up have the first chosen and take the keys, as a click on
    /// one does; with none up, the ones the tab kept come back
    /// (`bring_back_looks`), while `tab_looks` is on. A box about the tab in
    /// the side panel has the keys, so they are never the pictures' to give
    /// back, and it goes once the pictures show.
    pub fn choose_picture(&mut self, client: ClientId) {
        let is_under_a_box = self
            .clients
            .get(&client)
            .is_some_and(|c| c.overlays.main().iter().any(is_in_side_panel));
        // In the browser view, M-g gives the keys back as it does from the
        // pictures (src/browser).
        #[cfg(feature = "browser")]
        if !is_under_a_box && crate::browser::serve::give_keys_back(self, client) {
            return;
        }
        let released = !is_under_a_box
            && self.clients.get_mut(&client).is_some_and(|c| {
                let mut any = false;
                for p in c
                    .overlays
                    .of_mut(Window::Main)
                    .iter_mut()
                    .filter_map(|l| l.overlay.as_any_mut().downcast_mut::<Pictures>())
                    .filter(|p| p.chosen_file().is_some())
                {
                    p.release();
                    any = true;
                }
                any
            });
        if released {
            return self.overlays_changed(client);
        }
        let chosen = self.clients.get_mut(&client).is_some_and(|c| {
            c.overlays
                .of_mut(Window::Main)
                .iter_mut()
                .rev()
                .filter_map(|l| l.overlay.as_any_mut().downcast_mut::<Pictures>())
                .any(Pictures::choose_first)
        });
        if chosen {
            self.close_layers(client, is_in_side_panel);
            self.pictures_took_keys(client);
        } else if settings::is_on(settings::Key::TAB_LOOKS) {
            return self.bring_back_looks(client);
        } else {
            return self.say(
                Some(client),
                "No pictures are shown beside the pane to choose",
            );
        }
        self.overlays_changed(client);
    }

    /// M-g, or a click on its key in the tab's header, where the overlay on
    /// top would keep it from `choose_picture`: a box about the tab in the
    /// side panel, which takes every other key and closes at a click past
    /// it, or pictures with the keys, which give them up at such a click,
    /// so it would have them take the keys again. Whether it was.
    pub(super) fn takes_pictures_key(&mut self, client: ClientId, input: &Input) -> bool {
        let Some(c) = self.clients.get(&client) else {
            return false;
        };
        let Some(top) = c.overlays.layers.last() else {
            return false;
        };
        let is_theirs = match input {
            Input::Key(key) => {
                !c.prefix
                    && is_in_side_panel(top)
                    && self.bindings.root.get(key) == Some(&Action::ChoosePicture)
            }
            Input::Mouse(m) => {
                m.kind == MouseKind::Press
                    && m.button == MouseButton::Left
                    && (is_in_side_panel(top)
                        || pictures_of(top).is_some_and(|p| p.chosen_file().is_some()))
                    && c.header_keys.iter().any(|(r, button)| {
                        *button == Button::Pictures
                            && m.row == r.y
                            && (r.x..r.right()).contains(&m.col)
                    })
            }
            _ => false,
        };
        if is_theirs {
            self.choose_picture(client);
        }
        is_theirs
    }

    /// Whether M-g's key is in the tab's header, and lit while this client
    /// shows the tab's pictures (src/mux/header.rs).
    pub(crate) fn pictures_key(&self, c: &Client, tab: TabId) -> Option<bool> {
        let is_up = |l: &Layer| pictures_of(l).is_some_and(|p| p.tab == tab && p.area.is_some());
        settings::is_on(settings::Key::TAB_LOOKS).then(|| c.overlays.main().iter().any(is_up))
    }

    /// Whether a client shows `switchboard look`'s pictures beside the
    /// tab's pane, on the columns a view opened there would take.
    pub(crate) fn looks_beside(&self, tab: TabId) -> bool {
        self.clients.values().any(|c| {
            c.overlays
                .main()
                .iter()
                .any(|l| pictures_of(l).is_some_and(|p| p.tab == tab))
        })
    }

    /// Why the pictures a tab kept can't go in its side panel, once the views
    /// there have given way to them; none when they can.
    fn no_side_panel(&self, client: ClientId, tab: TabId, pdfs: bool) -> Option<&'static str> {
        match self.look_spare(client, tab, None, pdfs) {
            Spare::Gone(NO_SIDE_PANEL) if self.views_give_way(client, tab) => None,
            Spare::Gone(why) => Some(why),
            _ => None,
        }
    }

    /// Whether what fills a tab's side panel closes for the pictures.
    fn views_give_way(&self, client: ClientId, tab: TabId) -> bool {
        match self.clients.get(&client).filter(|c| c.native.is_some()) {
            Some(app) => app.has_view_beside(tab),
            None => self.views_in_side_panel(tab).is_some(),
        }
    }

    /// The views right of a tab's pane, or of its panes stacked by M-J, with
    /// those parked behind them, when closing them leaves the pictures room
    /// there; none with a split of yours among them. The pictures need less
    /// room than a view does, so this isn't `in_place::beside`.
    fn views_in_side_panel(&self, tab: TabId) -> Option<Vec<PaneId>> {
        let t = self
            .tabs
            .get(&tab)
            .filter(|t| !t.one_column() && !t.zoomed)?;
        let spread = self.session_of_tab(tab)?.spread_for(t);
        let runs_view = |p: PaneId| self.runs_view(p);
        let placed = t.layout.place(spread).panes;
        let (column, right): (Vec<_>, Vec<_>) =
            placed.into_iter().partition(|(_, r)| r.x == spread.x);
        let right: Vec<PaneId> = right.into_iter().map(|(p, _)| p).collect();
        let is_beside_your_pane = column.iter().any(|(p, _)| !runs_view(*p));
        if !is_beside_your_pane || !right.iter().all(|p| runs_view(*p)) {
            return None;
        }
        let mut left = t.layout.clone();
        for pane in &right {
            left.remove(*pane);
        }
        let own = t.opts.get(crate::mux::layout::OWN_WIDTH);
        let cap = crate::mux::layout::width_of(own.map(String::as_str));
        let alone = crate::mux::layout::capped(spread, cap);
        let has_room = left.one_column()
            && crate::mux::beside::spare_of(spread, alone).is_some_and(|r| holds_pictures(&r));
        has_room.then(|| self.with_parked_behind(tab, &right, &runs_view))?
    }

    /// Closes what the side panel shows (a box about the tab, the views
    /// there) for the pictures M-g brings back, and gives where they go;
    /// closes nothing when they can't go there.
    pub(super) fn take_side_panel_for_looks(
        &mut self,
        client: ClientId,
        tab: TabId,
        pdfs: bool,
    ) -> Spare {
        if let Some(why) = self.no_side_panel(client, tab, pdfs) {
            return Spare::Gone(why);
        }
        self.close_layers(client, is_in_side_panel);
        if self.is_native(client) {
            self.clear_beside_in_the_app(client, tab);
        } else if let Some(views) = self.views_in_side_panel(tab) {
            self.close_views(tab, views);
        }
        self.look_spare(client, tab, None, pdfs)
    }

    /// Shows again the pictures the tab in front kept (`@tab_looks`), read
    /// off the server's task, a file no longer there left out, in place of
    /// what the side panel shows (`take_side_panel_for_looks`), which stays
    /// until there are some to show; said when none are kept or there is no
    /// room beside the pane.
    fn bring_back_looks(&mut self, client: ClientId) {
        let Some(tab) = self
            .clients
            .get(&client)
            .and_then(|c| Some(self.session(&c.session)?.current))
        else {
            return;
        };
        let kept = pictures::kept(self.tab_opt(tab, pictures::LOOKS).as_deref());
        if kept.is_empty() {
            return self.say(Some(client), NONE_KEPT);
        }
        let has_pdf = kept.iter().any(|f| crate::mux::native::is_pdf(f));
        if let Some(why) = self.no_side_panel(client, tab, has_pdf) {
            return self.say(Some(client), &not_here(why));
        }
        let native = self.is_native(client);
        let on = self.clients.get(&client);
        let draws = on.is_some_and(|c| self.graphics_of(c).is_some());
        let tx = self.answers(client);
        tokio::task::spawn_blocking(move || {
            let mut shown = Vec::new();
            let (mut pdfs, mut undrawn) = (0, 0);
            for kept in kept {
                // Held to what `look` checks, links followed again, since
                // a file may have changed since it was shown.
                let Ok(file) = kept.canonicalize() else {
                    continue;
                };
                let Some(kind) = Kind::of(&file).filter(|_| file.is_file()) else {
                    continue;
                };
                if crate::trust::in_review_dir(&file) || untrusted(&file, &tx, Some(client)) {
                    continue;
                }
                // There still, but only the macOS app draws its pages.
                if kind == Kind::Pdf && !native {
                    pdfs += 1;
                    continue;
                }
                if kind == Kind::Picture && !draws {
                    undrawn += 1;
                    continue;
                }
                if let Some(mut read) = read(&file, kind, native, draws) {
                    read.img = pictures::scaled_to_side(read.img);
                    shown.push(read);
                }
            }
            let only_there = "A PDF shown in this tab shows beside the pane in the macOS app alone";
            let left_out = match (pdfs, undrawn) {
                (0, 0) => None,
                (0, _) => Some(not_here(NO_IMAGES)),
                _ => Some(only_there.to_string()),
            };
            let event = if shown.is_empty() {
                let gone = "The pictures shown in this tab are gone.";
                UiEvent::Said {
                    client: Some(client),
                    text: left_out.clone().unwrap_or_else(|| gone.to_string()),
                }
            } else {
                UiEvent::Look {
                    client,
                    tab,
                    shown,
                    before_after: false,
                    brought_back: true,
                    over: None,
                }
            };
            let left_out = left_out.filter(|_| matches!(event, UiEvent::Look { .. }));
            tx.send(Event::to::<Ui>(event));
            if let Some(text) = left_out {
                tx.send(Event::to::<Ui>(UiEvent::Said {
                    client: Some(client),
                    text,
                }));
            }
        });
    }

    /// Keeps the pictures `switchboard look` showed in a tab, newest first
    /// (`pictures::keep`), while `tab_looks` is on.
    pub(super) fn keep_looks<'a>(
        &mut self,
        tab: TabId,
        files: impl Iterator<Item = &'a std::path::Path>,
    ) {
        if !settings::is_on(settings::Key::TAB_LOOKS) {
            return;
        }
        let kept = pictures::keep(self.tab_opt(tab, pictures::LOOKS).as_deref(), files);
        self.set_tab_opt(tab, pictures::LOOKS, Some(&kept));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sb-look-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("other")).unwrap();
        dir
    }

    #[test]
    fn a_copy_is_named_after_the_tab_and_the_file_left_as_it_was() {
        let tmp = temp("copy");
        let cache = tmp.join("look");
        let (a, b) = (tmp.join("shot.png"), tmp.join("other/shot.png"));
        std::fs::write(&a, "one").unwrap();
        std::fs::write(&b, "two").unwrap();
        let now = SystemTime::now();
        let first = titled_copy(&cache, &a, 3, now).unwrap();
        let second = titled_copy(&cache, &b, 3, now).unwrap();
        for (copy, text) in [(&first, "one"), (&second, "two")] {
            assert!(copy.starts_with(&cache));
            assert_eq!(copy.file_name().unwrap(), "tab-3 shot.png");
            assert_eq!(std::fs::read_to_string(copy).unwrap(), text);
            assert!(std::fs::metadata(copy).unwrap().permissions().readonly());
        }
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "one");
        assert!(!std::fs::metadata(&a).unwrap().permissions().readonly());
        // Shown again once changed: the copy is the new one.
        std::fs::write(&a, "three").unwrap();
        assert_eq!(titled_copy(&cache, &a, 3, now).unwrap(), first);
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "three");
        // One gone since leaves nothing behind.
        let kept = std::fs::read_dir(&cache).unwrap().count();
        assert!(titled_copy(&cache, &tmp.join("gone.png"), 3, now).is_err());
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), kept);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_copy_over_a_day_old_goes_as_another_is_made() {
        let tmp = temp("old");
        let cache = tmp.join("look");
        let (a, b) = (tmp.join("a.png"), tmp.join("b.png"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let made = SystemTime::now();
        let hour = Duration::from_secs(60 * 60);
        let first = titled_copy(&cache, &a, 3, made).unwrap();
        titled_copy(&cache, &b, 3, made + hour * 23).unwrap();
        assert!(first.exists(), "kept a day");
        let last = titled_copy(&cache, &b, 3, made + hour * 25).unwrap();
        assert!(!first.parent().unwrap().exists(), "gone with its folder");
        assert!(last.exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
