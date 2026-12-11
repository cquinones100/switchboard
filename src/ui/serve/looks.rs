//! M-g, "Show this tab's pictures and move into them" (UX 2.0 boards 170
//! and 221): the pictures beside the pane chosen or their keys given back,
//! and the files `switchboard look` showed in a tab kept as its
//! `@tab_looks` option (`pictures::keep`) and brought back once they have
//! closed. A module of the overlays' `serve.rs`, whose private helpers
//! (`look_spare`, `untrusted`, `pictures_took_keys`) it shares.

use super::*;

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

impl Server {
    /// M-g, "Show this tab's pictures and move into them" (UX 2.0 boards
    /// 170 and 221): pictures holding the keys give them back, as Esc does;
    /// pictures up have the first chosen and take the keys, as a click on
    /// one does; with none up, the ones the tab kept come back
    /// (`bring_back_looks`), while `tab_looks` is on.
    pub fn choose_picture(&mut self, client: ClientId) {
        let released = self.clients.get_mut(&client).is_some_and(|c| {
            let mut any = false;
            for p in c
                .overlays
                .layers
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
                .layers
                .iter_mut()
                .rev()
                .filter_map(|l| l.overlay.as_any_mut().downcast_mut::<Pictures>())
                .any(Pictures::choose_first)
        });
        if chosen {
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

    /// Shows again the pictures the tab in front kept (`@tab_looks`), read
    /// off the server's task, a file no longer there left out; said when
    /// none are kept or there is no room beside the pane.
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
        if let Spare::Gone(why) = self.look_spare(client, tab) {
            return self.say(Some(client), &not_here(why));
        }
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let mut shown = Vec::new();
            for kept in kept {
                // Held to what `look` checks, links followed again, since
                // a file may have changed since it was shown.
                let Ok(file) = kept.canonicalize() else {
                    continue;
                };
                if !file.is_file()
                    || Kind::of(&file) != Some(Kind::Picture)
                    || crate::trust::in_review_dir(&file)
                    || untrusted(&file, &tx, Some(client))
                {
                    continue;
                }
                if let Ok(img) = picture::decode(&file).map(pictures::scaled_to_side) {
                    shown.push(pictures::Shown {
                        title: file
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        file,
                        img,
                    });
                }
            }
            let event = if shown.is_empty() {
                UiEvent::Said {
                    client: Some(client),
                    text: "The pictures shown in this tab are gone.".to_string(),
                }
            } else {
                UiEvent::Look {
                    client,
                    tab,
                    shown,
                    before_after: false,
                    brought_back: true,
                }
            };
            let _ = tx.send(Event::to::<Ui>(event));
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
