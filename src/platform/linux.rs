//! Linux, through the desktop's D-Bus services (the Secret Service,
//! notifications, logind, GNOME's and KDE's idle monitors) and the tools a
//! desktop ships with, secrets falling back to a private file where there is
//! no keyring.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{Result, anyhow};
use serde_json::Value;
use zbus::{Connection, OwnedFd, OwnedObjectPath, OwnedVariant, Proxy, Variant};

use super::Presence;
use crate::{paths, util};

pub const NAME: &str = "Linux";
pub const REVEAL_LABEL: &str = "Show in the file manager";
pub const VIEWER_LABEL: &str = "Open in the viewer";

/// Where Homebrew on Linux puts rustup's `cargo`, which it leaves off the
/// PATH.
pub const RUSTUP_DIRS: [&str; 1] = ["/home/linuxbrew/.linuxbrew/opt/rustup/bin"];
/// Where Tailscale's command line is when it isn't on the PATH.
pub const TAILSCALE_PATHS: [&str; 1] = ["/usr/sbin/tailscale"];

// ── Secrets ─────────────────────────────────────────────────────────────────

const SECRETS: &str = "org.freedesktop.secrets";
const SECRETS_PATH: &str = "/org/freedesktop/secrets";
const SECRETS_SERVICE: &str = "org.freedesktop.Secret.Service";

/// The Secret Service's item with these attributes, when the desktop has a
/// keyring (GNOME Keyring, KWallet) and it is unlocked; a locked one isn't
/// asked to unlock, since nothing here can answer its prompt.
fn secret_service_get(attributes: &HashMap<&str, &str>) -> Option<String> {
    zbus::block_on(async {
        let conn = Connection::session().await.ok()?;
        let service = Proxy::new(&conn, SECRETS, SECRETS_PATH, SECRETS_SERVICE)
            .await
            .ok()?;
        let (_, session): (OwnedVariant, OwnedObjectPath) = service
            .call("OpenSession", &("plain", Variant::from("")))
            .await
            .ok()?;
        let (unlocked, _locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            service.call("SearchItems", &(attributes,)).await.ok()?;
        let item = unlocked.into_iter().next()?;
        let secrets: HashMap<OwnedObjectPath, (OwnedObjectPath, Vec<u8>, Vec<u8>, String)> =
            service
                .call("GetSecrets", &(vec![item.clone()], &session))
                .await
                .ok()?;
        let _ = close_session(&conn, &session).await;
        let (_, _, value, _) = secrets.get(&item)?;
        String::from_utf8(value.clone()).ok()
    })
}

async fn close_session(conn: &Connection, session: &OwnedObjectPath) -> zbus::Result<()> {
    let proxy = Proxy::new(
        conn,
        SECRETS,
        session.as_str(),
        "org.freedesktop.Secret.Session",
    )
    .await?;
    proxy.call::<_, _, ()>("Close", &()).await
}

fn secret_service_set(attributes: &HashMap<&str, &str>, label: &str, value: &str) -> Result<()> {
    zbus::block_on(async {
        let conn = Connection::session().await?;
        let service = Proxy::new(&conn, SECRETS, SECRETS_PATH, SECRETS_SERVICE).await?;
        let (_, session): (OwnedVariant, OwnedObjectPath) = service
            .call("OpenSession", &("plain", Variant::from("")))
            .await?;
        let collection = Proxy::new(
            &conn,
            SECRETS,
            "/org/freedesktop/secrets/aliases/default",
            "org.freedesktop.Secret.Collection",
        )
        .await?;
        let mut properties: HashMap<&str, Variant> = HashMap::new();
        properties.insert("org.freedesktop.Secret.Item.Label", Variant::from(label));
        properties.insert(
            "org.freedesktop.Secret.Item.Attributes",
            Variant::from(attributes.clone()),
        );
        let secret = (
            session.clone(),
            Vec::<u8>::new(),
            value.as_bytes().to_vec(),
            "text/plain",
        );
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = collection
            .call("CreateItem", &(properties, secret, true))
            .await?;
        let _ = close_session(&conn, &session).await;
        if prompt.as_str() != "/" {
            return Err(anyhow!("the keyring is locked"));
        }
        Ok(())
    })
}

fn file_secrets() -> serde_json::Map<String, Value> {
    util::read_json_object(super::secrets_file())
}

pub fn secret(service: &str, account: Option<&str>) -> Option<String> {
    let mut attributes = HashMap::from([("service", service)]);
    if let Some(a) = account {
        attributes.insert("account", a);
    }
    secret_service_get(&attributes).or_else(|| {
        file_secrets()
            .get(service)
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

pub fn set_secret(service: &str, account: &str, value: &str) -> Result<String> {
    let attributes = HashMap::from([("service", service), ("account", account)]);
    if secret_service_set(&attributes, &format!("Switchboard: {service}"), value).is_ok() {
        return Ok(format!("the keyring, as {service}"));
    }
    // No keyring to keep it (a server, WSL): a file only you can read.
    let file = super::secrets_file();
    let mut secrets = file_secrets();
    secrets.insert(service.to_string(), Value::from(value));
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("json.tmp");
    util::write_private(
        &tmp,
        format!("{}\n", util::json_pretty(&Value::Object(secrets))),
        false,
    )?;
    std::fs::rename(&tmp, &file)?;
    Ok(paths::tilde(&file))
}

// ── The clipboard ───────────────────────────────────────────────────────────

fn wsl() -> bool {
    std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .is_ok_and(|r| r.to_lowercase().contains("microsoft"))
}

fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// The clipboard tool this desktop has, with its arguments for copying and
/// pasting: Wayland's, X's, or Windows' under WSL.
fn clipboard_tool() -> Option<(
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
)> {
    let tools: [(&str, &[&str], &[&str], bool); 4] = [
        ("wl-copy", &[], &[], env_set("WAYLAND_DISPLAY")),
        (
            "xclip",
            &["-selection", "clipboard"],
            &["-selection", "clipboard", "-o"],
            env_set("DISPLAY"),
        ),
        (
            "xsel",
            &["--clipboard", "--input"],
            &["--clipboard", "--output"],
            env_set("DISPLAY"),
        ),
        ("clip.exe", &[], &[], wsl()),
    ];
    tools
        .into_iter()
        .find(|(name, _, _, usable)| *usable && util::which(name).is_some())
        .map(|(n, c, p, _)| (n, c, p))
}

pub fn open_files_cap() -> Option<libc::rlim_t> {
    None
}

pub fn copy(text: &str) -> Result<()> {
    let (name, args, _) = clipboard_tool().ok_or_else(|| anyhow!("no clipboard here"))?;
    util::run_with_input(Command::new(name).args(args), text.as_bytes()).map(|_| ())
}

pub fn paste() -> Option<String> {
    match clipboard_tool() {
        Some(("wl-copy", _, _)) => util::try_run("wl-paste", ["-n"]),
        Some(("clip.exe", _, _)) => util::try_run(
            "powershell.exe",
            ["-NoProfile", "-Command", "Get-Clipboard"],
        )
        .map(|t| t.replace("\r\n", "\n").trim_end_matches('\n').to_string()),
        Some((name, _, args)) => util::try_run(name, args),
        None => None,
    }
}

// ── Notifications ───────────────────────────────────────────────────────────

pub fn notify(title: &str, text: &str) {
    let _ = zbus::block_on(async {
        let conn = Connection::session().await?;
        let proxy = Proxy::new(
            &conn,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        )
        .await?;
        let hints: HashMap<&str, Variant> = HashMap::new();
        proxy
            .call::<_, _, u32>(
                "Notify",
                &(
                    "Switchboard",
                    0u32,
                    "",
                    title,
                    text,
                    Vec::<&str>::new(),
                    hints,
                    -1i32,
                ),
            )
            .await
    });
}

// ── Presence ────────────────────────────────────────────────────────────────

pub fn presence() -> Presence {
    zbus::block_on(async {
        let session = Connection::session().await.ok();
        let system = Connection::system().await.ok();
        let logind = match &system {
            Some(conn) => Proxy::new(
                conn,
                "org.freedesktop.login1",
                "/org/freedesktop/login1/session/auto",
                "org.freedesktop.login1.Session",
            )
            .await
            .ok(),
            None => None,
        };
        let mut idle_ms = None;
        let mut screensaver_active = None;
        if let Some(conn) = &session {
            // GNOME's idle monitor, to the millisecond.
            if let Ok(p) = Proxy::new(
                conn,
                "org.gnome.Mutter.IdleMonitor",
                "/org/gnome/Mutter/IdleMonitor/Core",
                "org.gnome.Mutter.IdleMonitor",
            )
            .await
            {
                idle_ms = p
                    .call::<_, _, u64>("GetIdletime", &())
                    .await
                    .ok()
                    .map(|ms| ms as f64);
            }
            // KDE's (and others') screensaver, to the second.
            if let Ok(p) = Proxy::new(
                conn,
                "org.freedesktop.ScreenSaver",
                "/org/freedesktop/ScreenSaver",
                "org.freedesktop.ScreenSaver",
            )
            .await
            {
                if idle_ms.is_none() {
                    idle_ms = p
                        .call::<_, _, u32>("GetSessionIdleTime", &())
                        .await
                        .ok()
                        .map(|s| s as f64 * 1000.0);
                }
                screensaver_active = p.call::<_, _, bool>("GetActive", &()).await.ok();
            }
        }
        let mut locked = None;
        if let Some(p) = &logind {
            locked = p.get_property::<bool>("LockedHint").await.ok();
            if idle_ms.is_none() {
                // logind only knows idle past the desktop's own threshold.
                if let (Ok(idle), Ok(since)) = (
                    p.get_property::<bool>("IdleHint").await,
                    p.get_property::<u64>("IdleSinceHint").await,
                ) {
                    idle_ms = Some(if idle && since > 0 {
                        ((util::now_ms() * 1000 - since as i64).max(0) / 1000) as f64
                    } else {
                        0.0
                    });
                }
            }
        }
        Presence {
            idle_ms,
            locked: locked.or(screensaver_active),
        }
    })
}

// ── Staying awake ───────────────────────────────────────────────────────────

/// A logind sleep inhibitor: the computer stays awake while its descriptor is open.
pub struct KeepAwake(#[allow(dead_code)] OwnedFd);

pub fn keep_awake(why: &str) -> Option<KeepAwake> {
    zbus::block_on(async {
        let conn = Connection::system().await.ok()?;
        let manager = Proxy::new(
            &conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .await
        .ok()?;
        let fd: OwnedFd = manager
            .call("Inhibit", &("sleep:idle", "Switchboard", why, "block"))
            .await
            .ok()?;
        Some(KeepAwake(fd))
    })
}

// ── Apps ────────────────────────────────────────────────────────────────────

pub const CLAUDE_MANAGED_SETTINGS: &str = "/etc/claude-code/managed-settings.json";

pub const CHROME_AGENT_SYSTEM: &str = "X11; Linux x86_64";

pub fn chrome_local_state() -> Option<PathBuf> {
    [
        "google-chrome",
        "chromium",
        "google-chrome-beta",
        "google-chrome-unstable",
    ]
    .iter()
    .map(|dir| paths::home_join(format!(".config/{dir}/Local State")))
    .find(|p| p.is_file())
    .or_else(|| Some(paths::home_join(".config/google-chrome/Local State")))
}

pub fn front_app() -> Option<String> {
    None
}

pub fn open(target: &str) -> Result<()> {
    let quiet = |name: &str, args: &[&str]| {
        Command::new(name)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if wsl() {
        if util::which("wslview").is_some() && quiet("wslview", &[target]) {
            return Ok(());
        }
        // Windows opens a link, or a file by its Windows path.
        let windows_path = if target.contains("://") {
            Some(target.to_string())
        } else {
            util::try_run("wslpath", ["-w", target]).map(|p| p.trim().to_string())
        };
        if let Some(t) = windows_path {
            // explorer.exe exits 1 even when it opened it.
            if Command::new("explorer.exe")
                .arg(&t)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok()
            {
                return Ok(());
            }
        }
    }
    if util::which("xdg-open").is_some() && quiet("xdg-open", &[target]) {
        return Ok(());
    }
    if util::which("gio").is_some() && quiet("gio", &["open", target]) {
        return Ok(());
    }
    Err(anyhow!("nothing here opens {target}: install xdg-utils"))
}

/// The file's folder, opened as `open` opens anything: Linux's file
/// managers have no one way to be told which file to choose in it.
pub fn reveal(file: &std::path::Path) -> Result<()> {
    let folder = file.parent().unwrap_or(file);
    open(&folder.to_string_lossy())
}

/// What Windows PowerShell runs under WSL for the clipboard's picture,
/// saved as a PNG and written to stdout as it is, past PowerShell's text
/// pipeline, so nothing changes a byte on its way to WSL; it exits 1 when
/// there is none. A picture file copied in Explorer is read from the file
/// itself, whole and with its transparency (Explorer puts only the file
/// there, or a bitmap of it beside it); otherwise the image on the
/// clipboard is taken (a screenshot, a picture copied in a browser). The
/// clipboard wants a single-threaded apartment, which `-Sta` gives.
const WINDOWS_CLIPBOARD_PNG: &str = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing; \
     $image = $null; \
     foreach ($file in [System.Windows.Forms.Clipboard]::GetFileDropList()) { \
     try { $image = [System.Drawing.Image]::FromFile($file); break } catch {} }; \
     if ($image -eq $null) { $image = [System.Windows.Forms.Clipboard]::GetImage() }; \
     if ($image -eq $null) { exit 1 }; \
     $png = New-Object System.IO.MemoryStream; \
     $image.Save($png, [System.Drawing.Imaging.ImageFormat]::Png); \
     $out = [Console]::OpenStandardOutput(); \
     $out.Write($png.ToArray(), 0, $png.Length); \
     $out.Flush()";

/// The clipboard's PNG: Windows' through its PowerShell under WSL, asked
/// first since WSLg sets `WAYLAND_DISPLAY` and `DISPLAY`, so a Linux
/// clipboard tool installed there would otherwise be chosen and see only
/// what WSLg passes over; else, or when PowerShell can't be reached,
/// Wayland's or X's clipboard tool.
pub fn paste_image(file: &std::path::Path) -> bool {
    let windows = wsl()
        .then(|| windows_png(std::path::Path::new("powershell.exe")))
        .flatten();
    let png = windows.or_else(|| match clipboard_tool() {
        Some(("wl-copy", _, _)) => png_from(Command::new("wl-paste").args(["--type", "image/png"])),
        Some(("xclip", _, _)) => png_from(Command::new("xclip").args([
            "-selection",
            "clipboard",
            "-t",
            "image/png",
            "-o",
        ])),
        _ => None,
    });
    png.is_some_and(|png| std::fs::write(file, png).is_ok())
}

/// The picture on Windows' clipboard as a PNG, from its PowerShell
/// (`powershell`) under WSL, when there is one.
fn windows_png(powershell: &std::path::Path) -> Option<Vec<u8>> {
    png_from(Command::new(powershell).args([
        "-NoProfile",
        "-NonInteractive",
        "-Sta",
        "-Command",
        WINDOWS_CLIPBOARD_PNG,
    ]))
}

/// What `command` writes, when it succeeds and that is a PNG.
fn png_from(command: &mut Command) -> Option<Vec<u8>> {
    let out = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && out.stdout.starts_with(b"\x89PNG")).then_some(out.stdout)
}

/// No tool every Linux desktop has makes a video's thumbnail.
pub fn video_frame(_video: &std::path::Path, _out: &std::path::Path, _size: u32) -> bool {
    false
}

/// Linux has no Quick Look: the file opens in what the desktop opens it with.
pub fn preview(file: &std::path::Path) -> Result<()> {
    open(&file.to_string_lossy())
}

// ── Option as Alt ───────────────────────────────────────────────────────────

/// Option is a Mac's key: a Linux terminal sends Alt as it is.
pub fn option_as_alt(_app: super::TerminalApp) -> Option<(bool, String)> {
    None
}

pub fn set_option_as_alt(_app: super::TerminalApp) -> Result<()> {
    Err(anyhow!("Option as Alt is a Mac terminal's setting"))
}

// ── The sandbox ─────────────────────────────────────────────────────────────

// Linux has namespaces and seccomp, but a sandbox made of them is a program
// of its own to install (bubblewrap, firejail), which Switchboard doesn't
// ask for, so someone else's code isn't run sealed here.
pub fn sandbox_ready() -> Result<(), String> {
    Err("--sealed needs a sandbox, and Linux has none without installing another program (macOS has sandbox-exec built in), so someone else's code isn't run here: read it with switchboard pr-risk, review it with switchboard codex-review -C, and try it on a Mac".into())
}

pub fn sandboxed(
    _profile: &std::path::Path,
    _program: &std::path::Path,
) -> Result<Vec<String>, String> {
    sandbox_ready().map(|_| Vec::new())
}

pub fn user_dir() -> Option<PathBuf> {
    None
}

pub fn sealed_build() -> (Vec<PathBuf>, Vec<(String, String)>) {
    (Vec::new(), Vec::new())
}

pub const APPS_RUN_ONCE: bool = false;

pub fn unlist_app(_app: &std::path::Path) {}

pub fn unlist_app_for_a_minute(_app: &std::path::Path) {}

pub fn clone_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    // Made here first, so a failure removes only what this call made.
    std::fs::create_dir(to)?;
    let cloned = clone_each(from, to);
    if cloned.is_err() {
        let _ = std::fs::remove_dir_all(to);
    }
    cloned
}

/// `from`'s folders made again, its links copied and each file cloned with
/// `FICLONE`, stopping at the first that can't be.
fn clone_each(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    if !to.exists() {
        std::fs::create_dir(to)?;
    }
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            clone_each(&src, &dst)?;
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&src)?, &dst)?;
        } else if kind.is_file() {
            let input = std::fs::File::open(&src)?;
            let mode = input.metadata()?.permissions().mode();
            let output = std::fs::File::create_new(&dst)?;
            // SAFETY: both descriptors are open files that live through the call.
            if unsafe { libc::ioctl(output.as_raw_fd(), libc::FICLONE, input.as_raw_fd()) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            output.set_permissions(std::fs::Permissions::from_mode(mode))?;
            output.set_modified(input.metadata()?.modified()?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Under WSL the clipboard's picture comes from Windows PowerShell
    /// called as here, which a stand-in as strict as it takes: nothing when
    /// the clipboard holds no picture, its PNG when it does.
    #[test]
    fn windows_clipboard_s_picture_comes_through_powershell() {
        let dir = std::env::temp_dir().join(format!("sb-wsl-png-{}", std::process::id()));
        let bin = dir.join("bin");
        let clipboard = dir.join("clipboard");
        crate::stand_in::desktop(&bin, &["powershell.exe"], &dir.join("log"), &clipboard);
        let powershell = bin.join("powershell.exe");
        assert_eq!(windows_png(&powershell), None, "no picture there");
        let png = b"\x89PNG\r\n\x1a\nthe rest".to_vec();
        std::fs::write(dir.join("clipboard.png"), &png).unwrap();
        assert_eq!(windows_png(&powershell), Some(png));
        crate::stand_in::assert_none_refused(&bin);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
