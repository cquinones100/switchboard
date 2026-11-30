//! Compiles the skills in `assets/skills/` into the binary, so `switchboard
//! setup skills` can write them out with nothing beside the binary: a table
//! of each file's path under `assets/skills/` and its bytes
//! (`include_bytes!`), written to `$OUT_DIR/skills.rs` for src/setup/skills.rs
//! to include. What setup.sh linked from a clone, the binary now carries.
//!
//! Which files are a skill's is src/skill_files.rs's walk (no `node_modules`,
//! no hidden files), which src/assets.rs shares: a build from a clone reads
//! the skills, Claude's settings, Switchboard's instructions and the
//! settings list from the clone's `assets/` while it is there, so a change
//! landed there is live with no rebuild, and falls back to what this table
//! carries.
//!
//! It writes a `Key` constant for each setting `assets/settings.json` lists
//! (`$OUT_DIR/setting_keys.rs`, included by src/settings.rs), so a setting
//! is read by a key the compiler checks.
//!
//! It also names the commit the binary is built from, for `switchboard
//! --version` and so a release can be traced to its source (`commit`), and,
//! in a build that isn't a release, the checkout and target directory it is
//! built in, and the main clone it belongs to, which M-p's restart builds
//! (`checkout`).

use std::fs;
use std::path::PathBuf;

#[path = "src/mux/main_clone.rs"]
mod main_clone;
#[path = "src/skill_files.rs"]
mod skill_files;

fn main() {
    let root = manifest_dir().join("assets/skills");
    println!("cargo:rerun-if-changed=assets/skills");
    let files = skill_files::under(&root);
    let mut table = String::from(
        "/// Every file of every skill: its path under `assets/skills/`, and its bytes.\n\
         pub static FILES: &[(&str, &[u8])] = &[\n",
    );
    for file in &files {
        let rel = skill_files::relative(&root, file).expect("under assets/skills");
        table.push_str(&format!(
            "    ({rel:?}, include_bytes!({:?})),\n",
            file.to_string_lossy()
        ));
    }
    table.push_str("];\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    fs::write(out.join("skills.rs"), table).expect("the table written");
    setting_keys();
    commit();
    checkout();
}

/// A constant for each setting `assets/settings.json` lists, as `Key::<KEY>`
/// in `$OUT_DIR/setting_keys.rs` for src/settings.rs to include, so code
/// reads a setting through one of them and a key the schema lacks fails to
/// compile; `Key::ALL` lists them in the schema's order.
fn setting_keys() {
    println!("cargo:rerun-if-changed=assets/settings.json");
    let schema = fs::read_to_string(manifest_dir().join("assets/settings.json"))
        .expect("assets/settings.json read");
    let all: Vec<serde_json::Value> = serde_json::from_str(&schema).expect("the schema a list");
    let keys: Vec<&str> = all
        .iter()
        .map(|o| o["key"].as_str().expect("each setting has a key"))
        .collect();
    let mut out = String::from("impl Key {\n");
    for key in &keys {
        out.push_str(&format!(
            "    pub const {}: Key = Key({key:?});\n",
            key.to_uppercase()
        ));
    }
    out.push_str("    /// Every setting, in the schema's order.\n    pub const ALL: &[Key] = &[\n");
    for key in &keys {
        out.push_str(&format!("        Key::{},\n", key.to_uppercase()));
    }
    out.push_str("    ];\n}\n");
    let dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    fs::write(dir.join("setting_keys.rs"), out).expect("the keys written");
}

/// The checkout and the target directory this build is in, as
/// `SWITCHBOARD_CHECKOUT` and `SWITCHBOARD_TARGET_DIR`, and the main clone
/// the checkout belongs to, as `SWITCHBOARD_MAIN_CLONE`
/// (src/mux/main_clone.rs), for M-p's "Restart Switchboard on the latest
/// main" (src/mux/latest.rs) to build: the main clone, since a
/// worktree is removed once its work lands; all empty in a release build (`SWITCHBOARD_RELEASE` set), which
/// has no checkout on the computer it runs on. The target directory is the
/// one holding `OUT_DIR` that cargo marks with its `CACHEDIR.TAG`, so a
/// build for another target (`--target`) names it too. With them goes the
/// `cargo` the build's PATH had (rustup's, which reads the checkout's
/// `rust-toolchain.toml`), as `SWITCHBOARD_CARGO`, for a server whose PATH
/// has none.
fn checkout() {
    println!("cargo:rerun-if-env-changed=SWITCHBOARD_RELEASE");
    let release = std::env::var("SWITCHBOARD_RELEASE").is_ok_and(|v| !v.is_empty() && v != "0");
    let (checkout, main, target, cargo) = if release {
        (String::new(), String::new(), String::new(), String::new())
    } else {
        let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
        let target = out
            .ancestors()
            .find(|dir| dir.join("CACHEDIR.TAG").is_file())
            .map(|dir| dir.display().to_string())
            .unwrap_or_default();
        let cargo = std::env::var_os("PATH")
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join("cargo"))
                    .find(|cargo| cargo.is_file())
            })
            .map(|cargo| cargo.display().to_string())
            .unwrap_or_default();
        let main = main_clone::of(&manifest_dir())
            .map(|dir| dir.display().to_string())
            .unwrap_or_default();
        (manifest_dir().display().to_string(), main, target, cargo)
    };
    println!("cargo:rustc-env=SWITCHBOARD_CHECKOUT={checkout}");
    println!("cargo:rustc-env=SWITCHBOARD_MAIN_CLONE={main}");
    println!("cargo:rustc-env=SWITCHBOARD_TARGET_DIR={target}");
    println!("cargo:rustc-env=SWITCHBOARD_CARGO={cargo}");
}

/// The checkout being built, read as the build script runs rather than
/// compiled into it (`env!`): a target directory shared by several
/// worktrees reuses one compiled build script for all of them, which would
/// otherwise read the skills and git of whichever worktree compiled it first,
/// gone once that worktree is removed.
fn manifest_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
}

/// The commit the binary is built from, for `switchboard --version`, as
/// `SWITCHBOARD_COMMIT`: the variable itself when the build is given one (a
/// build from a source archive, which has no `.git`), else git's short hash,
/// else "unknown" (no git, or no repository). Built again when HEAD moves:
/// git's own files for it are watched, which a worktree keeps apart from its
/// main clone.
fn commit() {
    println!("cargo:rerun-if-env-changed=SWITCHBOARD_COMMIT");
    if let Some(given) = std::env::var("SWITCHBOARD_COMMIT")
        .ok()
        .filter(|c| !c.trim().is_empty())
    {
        println!("cargo:rustc-env=SWITCHBOARD_COMMIT={}", given.trim());
        return;
    }
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(manifest_dir())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    for watched in [
        git(&["rev-parse", "--git-path", "HEAD"]),
        git(&["rev-parse", "--symbolic-full-name", "HEAD"])
            .filter(|r| r.starts_with("refs/"))
            .and_then(|r| git(&["rev-parse", "--git-path", &r])),
        git(&["rev-parse", "--git-path", "packed-refs"]),
    ]
    .into_iter()
    .flatten()
    {
        let path = manifest_dir().join(watched);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let commit = git(&["rev-parse", "--short=12", "HEAD"])
        .filter(|hash| !hash.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=SWITCHBOARD_COMMIT={commit}");
}
