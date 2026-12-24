//! macOS, through the commands it ships with.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;

use anyhow::{Result, anyhow};
use regex::Regex;

use super::Presence;
use crate::util;

pub const NAME: &str = "macOS";
pub const REVEAL_LABEL: &str = "Open in Finder";
pub const VIEWER_LABEL: &str = "Open in Preview";

/// Where Homebrew puts rustup's `cargo`, which it leaves off the PATH: Apple
/// silicon's prefix, then Intel's.
pub const RUSTUP_DIRS: [&str; 2] = ["/opt/homebrew/opt/rustup/bin", "/usr/local/opt/rustup/bin"];
/// Where Tailscale's command line is when it isn't on the PATH: the app's
/// own binary, from the App Store or the standalone download.
pub const TAILSCALE_PATHS: [&str; 1] = ["/Applications/Tailscale.app/Contents/MacOS/Tailscale"];

pub fn secret(service: &str, account: Option<&str>) -> Option<String> {
    let mut args = vec!["find-generic-password"];
    if let Some(a) = account {
        args.extend(["-a", a]);
    }
    args.extend(["-s", service, "-w"]);
    util::try_run("security", args)
}

/// Saves a secret through `security`'s interactive mode, the command on its
/// stdin, so the secret is never an argument any user's `ps` could read.
/// That mode exits 0 whatever a command does, saying a failure on stderr.
pub fn set_secret(service: &str, account: &str, value: &str) -> Result<String> {
    use std::io::Write;
    let line = keychain_line(service, account, value)?;
    let mut child = Command::new("security")
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| anyhow!("security: could not start: {e}"))?;
    {
        let mut stdin = child.stdin.take().expect("stdin piped");
        let _ = stdin.write_all(line.as_bytes());
    }
    let output = child.wait_with_output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() || !stderr.trim().is_empty() {
        return Err(anyhow!(
            "security failed: {}",
            stderr.lines().next().unwrap_or("").trim()
        ));
    }
    Ok(format!("the Keychain, as {service}"))
}

/// The line `security -i` reads to save a secret: the secret as hex
/// (`-X`), so any byte of it, a line break included, is kept as it is, and
/// the account and service in double quotes, a quote or backslash in them
/// escaped, as its own parser reads them. A line break in either would end
/// the command, so one holding one is refused. `security` reads a line of at
/// most `KEYCHAIN_LINE` bytes, taking the rest as another command, so a
/// longer one (a secret of about 2000 bytes) is refused too.
fn keychain_line(service: &str, account: &str, value: &str) -> Result<String> {
    if [service, account].iter().any(|v| v.contains(['\n', '\r'])) {
        return Err(anyhow!("a Keychain item's name can't hold a line break"));
    }
    if value.is_empty() {
        return Err(anyhow!("there is no secret to store"));
    }
    let quoted = |v: &str| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
    let hex: String = value.bytes().map(|b| format!("{b:02x}")).collect();
    let line = format!(
        "add-generic-password -U -a {} -s {} -X {hex}",
        quoted(account),
        quoted(service),
    );
    if line.len() > KEYCHAIN_LINE {
        return Err(anyhow!(
            "the secret is too long for the Keychain's security command to take on its input"
        ));
    }
    Ok(line + "\n")
}

/// The longest line `security -i` reads as one command, its line break left
/// out (macOS 26).
const KEYCHAIN_LINE: usize = 4095;

pub fn open_files_cap() -> Option<libc::rlim_t> {
    libc::rlim_t::try_from(libc::FD_SETSIZE).ok()
}

pub fn copy(text: &str) -> Result<()> {
    util::run_with_input(&mut Command::new("pbcopy"), text.as_bytes()).map(|_| ())
}

pub fn paste() -> Option<String> {
    util::try_run("pbpaste", [] as [&str; 0])
}

pub fn notify(title: &str, text: &str) {
    // The text and title as arguments, so neither is read as AppleScript.
    let _ = Command::new("osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 1 of argv) with title (item 2 of argv)",
            "-e",
            "end run",
            text,
            title,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

// macOS keeps the time since the last keyboard or mouse input (HIDIdleTime, in
// nanoseconds, on IOHIDSystem), and marks the console session locked
// (CGSSessionScreenIsLocked on the IORegistry's root) while the lock screen is
// up; ioreg reads both without any permission.
static IDLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""HIDIdleTime" = (\d+)"#).unwrap());
static LOCKED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""CGSSessionScreenIsLocked"\s*=\s*Yes"#).unwrap());

pub fn presence() -> Presence {
    let idle_ms = util::try_run("ioreg", ["-c", "IOHIDSystem", "-d", "4"])
        .and_then(|out| IDLE.captures(&out).and_then(|c| c[1].parse::<f64>().ok()))
        .map(|ns| ns / 1e6);
    let locked = util::try_run("ioreg", ["-n", "Root", "-d", "1"]).map(|out| LOCKED.is_match(&out));
    Presence { idle_ms, locked }
}

pub struct KeepAwake(Child);

impl Drop for KeepAwake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn keep_awake(_why: &str) -> Option<KeepAwake> {
    // -w: caffeinate ends with this process, however it ends.
    Command::new("caffeinate")
        .args(["-is", "-w", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
        .map(KeepAwake)
}

pub const CLAUDE_MANAGED_SETTINGS: &str =
    "/Library/Application Support/ClaudeCode/managed-settings.json";

pub const CHROME_AGENT_SYSTEM: &str = "Macintosh; Intel Mac OS X 10_15_7";

pub fn chrome_local_state() -> Option<PathBuf> {
    Some(crate::paths::home_join(
        "Library/Application Support/Google/Chrome/Local State",
    ))
}

pub fn front_app() -> Option<String> {
    // From macOS's Launch Services.
    util::try_run(
        "/bin/sh",
        ["-c", r#"lsappinfo info -only name "$(lsappinfo front)""#],
    )
    .map(|s| s.trim().to_string())
}

pub fn open(target: &str) -> Result<()> {
    util::run("open", [target]).map(|_| ())
}

pub fn reveal(file: &std::path::Path) -> Result<()> {
    util::run("open", ["-R", &file.to_string_lossy()]).map(|_| ())
}

/// The pasteboard's PNG, or its TIFF made a PNG, as a screenshot copied
/// puts both there (notes/lua/notes/images.lua's `grab`). AppleScript's
/// `the clipboard as «class PNGf»` can't read an image the screenshot tool
/// hands over only when asked.
const GRAB: &str = r#"
ObjC.import("AppKit");
function run(argv) {
  const pb = $.NSPasteboard.generalPasteboard;
  let data = pb.dataForType("public.png");
  if (data.isNil()) {
    const tiff = pb.dataForType("public.tiff");
    if (tiff.isNil()) return "none";
    const rep = $.NSBitmapImageRep.imageRepWithData(tiff);
    if (rep.isNil()) return "none";
    data = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}));
  }
  return data.writeToFileAtomically(argv[0], true) ? "ok" : "none";
}
"#;

pub fn paste_image(file: &std::path::Path) -> bool {
    let path = file.to_string_lossy();
    util::try_run("osascript", ["-l", "JavaScript", "-e", GRAB, &path])
        .is_some_and(|out| out.trim() == "ok")
        && file.is_file()
}

/// Quick Look's thumbnail of a video, written into a folder of its own
/// beside `out` (it names the PNG after the video) and moved to `out`.
pub fn video_frame(video: &std::path::Path, out: &std::path::Path, size: u32) -> bool {
    let Some(name) = video.file_name() else {
        return false;
    };
    let dir = out.with_extension("frame-tmp");
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let made = Command::new("qlmanage")
        .arg("-t")
        .args(["-s", &size.to_string(), "-o"])
        .arg(&dir)
        .arg(video)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let mut png = name.to_os_string();
    png.push(".png");
    let moved = made && std::fs::rename(dir.join(png), out).is_ok();
    let _ = std::fs::remove_dir_all(&dir);
    moved
}

/// Quick Look's own app, which `qlmanage` on the PATH runs.
const QUICK_LOOK: &str =
    "/System/Library/Frameworks/QuickLook.framework/Versions/A/Resources/qlmanage.app";

/// How long `preview` waits for `open` to say whether Quick Look started.
const OPEN_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Quick Look, without leaving the terminal for an app. It is started
/// through `open`, which brings it to the front: `qlmanage -p` started by a
/// program that isn't the app in front (the server) makes its window and
/// never puts it on the screen (seen on macOS 26), so nothing showed.
/// `open` is given Quick Look as the app and the file only as its argument,
/// so the file is never opened by whatever app its type names. `open`
/// answers in a fraction of a second; one that hasn't within `OPEN_WAIT` is
/// left to finish by itself and taken as started, so no caller (Notes asks
/// from the loop that reads its keys) waits on one that stalls.
pub fn preview(file: &std::path::Path) -> Result<()> {
    let mut open = Command::new("open")
        .args(["-n", "-a", QUICK_LOOK, "--args", "-p"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| anyhow!("Couldn't start Quick Look: {e:#}"))?;
    let until = std::time::Instant::now() + OPEN_WAIT;
    let status = loop {
        match open.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Ok(None) => {
                std::thread::spawn(move || {
                    let _ = open.wait();
                });
                return Ok(());
            }
            Err(e) => return Err(anyhow!("Couldn't start Quick Look: {e:#}")),
        }
    };
    // How it ended is all that is kept: what `open` says is never read, so
    // nothing waits on whoever else holds its stderr.
    if status.success() {
        Ok(())
    } else {
        Err(anyhow!("Quick Look didn't start: open ended with {status}"))
    }
}

// ── Option as Alt ───────────────────────────────────────────────────────────

const PLISTBUDDY: &str = "/usr/libexec/PlistBuddy";

/// An app's preferences, exported to a file of their own for PlistBuddy to
/// read and change, removed when dropped.
struct Exported {
    domain: &'static str,
    file: PathBuf,
}

impl Exported {
    fn of(app: super::TerminalApp) -> Option<Exported> {
        let domain = match app {
            super::TerminalApp::Terminal => "com.apple.Terminal",
            super::TerminalApp::ITerm => "com.googlecode.iterm2",
        };
        let file =
            std::env::temp_dir().join(format!("switchboard-{domain}-{}.plist", std::process::id()));
        let exported = Exported { domain, file };
        util::run(
            "defaults",
            ["export", domain, &exported.file.to_string_lossy()],
        )
        .ok()?;
        Some(exported)
    }

    /// PlistBuddy's answer to one command, trimmed.
    fn ask(&self, command: &str) -> Option<String> {
        util::try_run(PLISTBUDDY, ["-c", command, &self.file.to_string_lossy()])
            .map(|s| s.trim().to_string())
    }

    /// Sets an entry, adding it as `kind` when it isn't there.
    fn set(&self, at: &str, kind: &str, value: &str) -> Result<()> {
        let file = self.file.to_string_lossy();
        if util::run(PLISTBUDDY, ["-c", &format!("Set {at} {value}"), &file]).is_err() {
            util::run(
                PLISTBUDDY,
                ["-c", &format!("Add {at} {kind} {value}"), &file],
            )?;
        }
        Ok(())
    }

    fn import(&self) -> Result<()> {
        util::run(
            "defaults",
            ["import", self.domain, &self.file.to_string_lossy()],
        )
        .map(|_| ())
    }
}

impl Drop for Exported {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// PlistBuddy wants a space in a key escaped.
fn plist_key(key: &str) -> String {
    key.replace(' ', "\\ ")
}

/// The default profile's entries that make Option act as Alt, its name,
/// and whether they are set.
fn option_entries(
    prefs: &Exported,
    app: super::TerminalApp,
) -> Option<(Vec<String>, String, bool)> {
    match app {
        super::TerminalApp::Terminal => {
            let profile = prefs.ask("Print :Default\\ Window\\ Settings")?;
            let at = format!(
                ":Window\\ Settings:{}:useOptionAsMetaKey",
                plist_key(&profile)
            );
            let set = prefs.ask(&format!("Print {at}")).as_deref() == Some("true");
            Some((vec![at], profile, set))
        }
        super::TerminalApp::ITerm => {
            let guid = prefs.ask("Print :Default\\ Bookmark\\ Guid")?;
            let mut i = 0;
            loop {
                let found = prefs.ask(&format!("Print :New\\ Bookmarks:{i}:Guid"))?;
                if found == guid {
                    let at = format!(":New\\ Bookmarks:{i}");
                    let name = prefs
                        .ask(&format!("Print {at}:Name"))
                        .unwrap_or_else(|| "Default".into());
                    let keys: Vec<String> =
                        ["Option\\ Key\\ Sends", "Right\\ Option\\ Key\\ Sends"]
                            .iter()
                            .map(|k| format!("{at}:{k}"))
                            .collect();
                    let set = keys
                        .iter()
                        .all(|k| prefs.ask(&format!("Print {k}")).as_deref() == Some("2"));
                    return Some((keys, name, set));
                }
                i += 1;
            }
        }
    }
}

pub fn option_as_alt(app: super::TerminalApp) -> Option<(bool, String)> {
    let prefs = Exported::of(app)?;
    let (_, profile, set) = option_entries(&prefs, app)?;
    Some((set, profile))
}

// ── The sandbox ─────────────────────────────────────────────────────────────

/// macOS's own sandbox, which applies a profile (src/platform/sandbox.rs) to
/// a program and everything it starts. Deprecated in its manual page for
/// years, it is still how macOS's own tools and Codex sandbox a command.
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

pub fn sandbox_ready() -> Result<(), String> {
    if std::path::Path::new(SANDBOX_EXEC).exists() {
        Ok(())
    } else {
        Err(format!(
            "--sealed needs macOS's sandbox, and {SANDBOX_EXEC} isn't there"
        ))
    }
}

pub fn sandboxed(
    profile: &std::path::Path,
    program: &std::path::Path,
) -> Result<Vec<String>, String> {
    sandbox_ready()?;
    Ok(vec![
        SANDBOX_EXEC.to_string(),
        "-f".to_string(),
        profile.to_string_lossy().into_owned(),
        program.to_string_lossy().into_owned(),
    ])
}

/// `getconf DARWIN_USER_DIR`'s parent, which holds your per-user temporary
/// (`T`) and cache (`C`) folders, every Neovim's socket among them.
pub fn user_dir() -> Option<PathBuf> {
    let dir = util::try_run("getconf", ["DARWIN_USER_DIR"])?;
    std::path::Path::new(dir.trim())
        .parent()?
        .canonicalize()
        .ok()
}

/// The C compiler's and git's own folders, as `xcrun -f` finds them, and the
/// SDK's path: /usr/bin's `cc` and `git` are shims that ask xcrun, which
/// keeps a cache in your per-user folder, which the sandbox closes.
pub fn sealed_build() -> (Vec<PathBuf>, Vec<(String, String)>) {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for tool in ["cc", "git"] {
        if let Some(found) = util::try_run("xcrun", ["-f", tool])
            && let Some(dir) = std::path::Path::new(found.trim()).parent()
            && !dirs.iter().any(|d| d == dir)
        {
            dirs.push(dir.to_path_buf());
        }
    }
    let env = util::try_run("xcrun", ["--show-sdk-path"])
        .map(|sdk| vec![("SDKROOT".to_string(), sdk.trim().to_string())])
        .unwrap_or_default();
    (dirs, env)
}

pub fn set_option_as_alt(app: super::TerminalApp) -> Result<()> {
    let prefs = Exported::of(app).ok_or_else(|| anyhow!("couldn't read its preferences"))?;
    let (entries, _, _) =
        option_entries(&prefs, app).ok_or_else(|| anyhow!("couldn't find its default profile"))?;
    for at in entries {
        match app {
            super::TerminalApp::Terminal => prefs.set(&at, "bool", "true")?,
            super::TerminalApp::ITerm => prefs.set(&at, "integer", "2")?,
        }
    }
    prefs.import()
}

/// Whether opening an app that runs already goes to the one running.
pub const APPS_RUN_ONCE: bool = true;

/// Launch Services' own tool for its list of apps.
const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/// Takes the app at `app` off Launch Services' list, running or not.
pub fn unlist_app(app: &std::path::Path) {
    let _ = util::try_run(LSREGISTER, ["-u".as_ref(), app.as_os_str()]);
}

/// Takes it off several times over the next minute, in a process of its own,
/// which goes on once this one has ended.
pub fn unlist_app_for_a_minute(app: &std::path::Path) {
    use std::os::unix::process::CommandExt;
    const AGAIN: &str = r#"for wait in 5 10 15 30; do sleep $wait; "$0" -u "$1"; done"#;
    let later = Command::new("/bin/sh")
        .args(["-c", AGAIN, LSREGISTER])
        .arg(app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    if let Ok(mut later) = later {
        // Reaped as it ends, while this process lasts.
        std::thread::spawn(move || later.wait());
    }
}

pub fn clone_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c =
        |p: &std::path::Path| CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
    // sys/clonefile.h: a link at `from` is cloned as the link, and each
    // file keeps its own access list rather than taking its new folder's.
    const CLONE_NOFOLLOW: u32 = 0x0001;
    const CLONE_ACL: u32 = 0x0004;
    let (src, dst) = (c(from)?, c(to)?);
    // SAFETY: both are NUL-terminated paths that live through the call.
    if unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), CLONE_NOFOLLOW | CLONE_ACL) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keychain_line_quotes_what_security_would_split() {
        assert_eq!(
            keychain_line("linear-api-key", r#"m"e\"#, "a\nb").unwrap(),
            "add-generic-password -U -a \"m\\\"e\\\\\" -s \"linear-api-key\" -X 610a62\n"
        );
        assert!(keychain_line("linear-api-key", "m\ne", "x").is_err());
        assert!(keychain_line("linear-api-key", "me", "").is_err());
        let fits = KEYCHAIN_LINE - "add-generic-password -U -a \"me\" -s \"s\" -X ".len();
        assert!(keychain_line("s", "me", &"a".repeat(fits / 2)).is_ok());
        assert!(keychain_line("s", "me", &"a".repeat(fits / 2 + 1)).is_err());
    }
}
