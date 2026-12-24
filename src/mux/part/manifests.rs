//! What the parts declare in their manifests, read where there is no server:
//! their palette commands, by name, and when each is listed.

use std::any::TypeId;

use switchboard_plugin_api::{Manifest, PaletteCommand, When};

use super::registry;

/// Every part's manifest, with the part it is: read once, from a registry
/// of its own, since a command's name is read where there is no server
/// (keys.json, the palette's tests).
pub fn manifests() -> &'static [(TypeId, Manifest)] {
    static MANIFESTS: std::sync::LazyLock<Vec<(TypeId, Manifest)>> =
        std::sync::LazyLock::new(|| {
            registry()
                .slots
                .iter()
                .map(|s| (s.id, (s.manifest)()))
                .collect()
        });
    &MANIFESTS
}

/// Every part's palette commands.
pub fn commands() -> impl Iterator<Item = &'static PaletteCommand> {
    manifests().iter().flat_map(|(_, m)| &m.palette)
}

/// The command keys.json and M-p name `name`, and the part it runs in: by
/// its name, a former one, or the prefix it begins with.
pub fn command(name: &str) -> Option<(TypeId, &'static PaletteCommand)> {
    manifests().iter().find_map(|(part, manifest)| {
        let named = |c: &&PaletteCommand| {
            c.name == name
                || c.formerly.iter().any(|f| f == name)
                || (c.name.ends_with(':') && name.starts_with(&c.name))
        };
        Some((*part, manifest.palette.iter().find(named)?))
    })
}

/// Whether a command's `When` holds now: its settings read as Settings
/// has them, a view as mission control shows it. An app's own command
/// (`InFront`) is never among the palette's rows: M-p lists it first,
/// from what the app in front offers (`palette::front_entries`).
pub fn holds(when: &When) -> bool {
    match when {
        When::Always => true,
        When::Never => false,
        When::Settings(names) => names
            .iter()
            .all(|n| crate::settings::Key::named(n).is_some_and(crate::settings::is_on)),
        When::View(slug) => crate::mission::views::slug_shows(slug),
        When::InFront(_) => false,
    }
}
