//! What `switchboard notes-index` answers, for the macOS app to put in
//! Spotlight's index (src/mux/native/spotlight.rs): each note's path, title
//! and text, its ID left out as wherever a note's words are searched. Paths
//! are under the notes directory's real one, as the app's watch on it
//! reports a change, so a folder that is a link reads the same, and a path
//! asked for is taken as the file system has it: macOS's `Process` hands a
//! program an accented name decomposed, whatever the file's own. The notes
//! are answered a page at a time, since the socket holds a message to a
//! size (`proto`'s `MAX_FRAME`), and Spotlight needs no more of a long note
//! than its start.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::id;

/// The most of a note's text indexed, and what a page of notes may hold
/// before the rest are left to the next, in bytes.
const MOST_OF_A_NOTE: usize = 1 << 20;
const PAGE: usize = 4 << 20;

/// The notes in `dir`, or only those at `paths` that are notes there: a
/// page of them, by path, from past `after`, with the last one's path as
/// `next` while more are left, and the paths of those that couldn't be read
/// (`unread`), which are still there.
pub fn index(dir: &Path, paths: &[String], after: Option<&str>) -> Value {
    page(dir, paths, after, PAGE)
}

fn page(dir: &Path, paths: &[String], after: Option<&str>, most: usize) -> Value {
    let dir = real(dir);
    let after = after.map(|p| real(Path::new(p)));
    let asked: HashSet<PathBuf> = paths.iter().map(|p| real(Path::new(p))).collect();
    let mut files = id::note_files(&dir);
    files.retain(|file| {
        (paths.is_empty() || asked.contains(file)) && after.as_ref().is_none_or(|a| file > a)
    });
    files.sort();
    let (mut notes, mut size, mut next) = (Vec::new(), 0, None);
    let mut unread = Vec::new();
    for (at, file) in files.iter().enumerate() {
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => {
                unread.push(file);
                continue;
            }
        };
        let note = note(file, &String::from_utf8_lossy(&bytes));
        size += note["text"].as_str().map_or(0, str::len);
        notes.push(note);
        if size >= most && at + 1 < files.len() {
            next = Some(file);
            break;
        }
    }
    json!({ "dir": dir, "notes": notes, "next": next, "unread": unread })
}

fn note(file: &Path, text: &str) -> Value {
    let mut text = id::without_ids(&id::lines_of(text)).join("\n");
    text.truncate(text.floor_char_boundary(MOST_OF_A_NOTE));
    let title = id::title_of(&text).unwrap_or_else(|| {
        file.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into()
    });
    json!({ "path": file, "title": title, "text": text })
}

/// A note's path in `dir`, as Notes names it, from its whole one; `None` for
/// what isn't a note (`id::note_files`), into which Notes would write an ID.
pub fn within(dir: &Path, path: &Path) -> Option<String> {
    let path = real(path);
    let rel = path.strip_prefix(real(dir)).ok()?;
    let is_hidden = rel
        .iter()
        .any(|part| part.to_string_lossy().starts_with('.'));
    let is_note = !is_hidden && rel.extension().is_some_and(|x| x == "md");
    rel.to_str().filter(|_| is_note).map(str::to_string)
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn notes_are_indexed_without_their_ids() {
        let tmp = std::env::temp_dir().join(format!("sbindex-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let dir = tmp.join("notes");
        fs::create_dir_all(dir.join("Work")).unwrap();
        fs::create_dir_all(dir.join(".trash")).unwrap();
        let link = tmp.join("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let own = id::new();
        fs::write(
            dir.join("Work/Plan.md"),
            id::with("# The plan\n\nturnips", &own),
        )
        .unwrap();
        fs::write(dir.join("Bare.md"), "").unwrap();
        fs::write(dir.join(".trash/Old.md"), "# Old").unwrap();
        let all = index(&link, &[], None);
        let real = dir.canonicalize().unwrap();
        assert_eq!(all["dir"], json!(real));
        assert_eq!(all["notes"].as_array().unwrap().len(), 2, "{all}");
        assert!(!all.to_string().contains(&own), "{all}");
        let plan = real.join("Work/Plan.md");
        let gone = real.join("Gone.md");
        let trashed = real.join(".trash/Old.md");
        let asked = [&plan, &gone].map(|p| p.display().to_string());
        let some = index(&link, &asked, None);
        assert_eq!(some["notes"][0]["path"], json!(plan));
        assert_eq!(some["notes"][0]["title"], "The plan");
        assert!(
            some["notes"][0]["text"]
                .as_str()
                .unwrap()
                .contains("turnips")
        );
        assert_eq!(some["notes"].as_array().unwrap().len(), 1);
        assert_eq!(some["unread"], json!([]));
        let shut = real.join("Shut.md");
        fs::write(&shut, "# Shut").unwrap();
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads it all the same.
        if fs::read(&shut).is_err() {
            assert_eq!(index(&dir, &[], None)["unread"], json!([shut]));
        }
        if cfg!(target_os = "macos") {
            fs::write(dir.join("Caf\u{e9}.md"), "# Coffee").unwrap();
            let decomposed = real.join("Cafe\u{301}.md");
            let coffee = index(&dir, &[decomposed.display().to_string()], None);
            assert_eq!(coffee["notes"][0]["path"], json!(real.join("Caf\u{e9}.md")));
            assert_eq!(within(&dir, &decomposed).as_deref(), Some("Caf\u{e9}.md"));
        }
        let trashed = index(&dir, &[trashed.display().to_string()], None);
        assert_eq!(trashed["notes"], json!([]));
        let bare = index(&dir, &[real.join("Bare.md").display().to_string()], None);
        assert_eq!(bare["notes"][0]["title"], "Bare");
        assert_eq!(within(&link, &plan).as_deref(), Some("Work/Plan.md"));
        assert_eq!(within(&dir, Path::new("/etc/passwd")), None);
        for other in [".notes.json", "list.csv", ".trash/Old.md"] {
            assert_eq!(within(&dir, &real.join(other)), None, "{other}");
        }
        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn notes_too_long_for_one_answer_come_a_page_at_a_time() {
        let dir = std::env::temp_dir().join(format!("sbpages-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in ["c", "a", "b"] {
            fs::write(
                dir.join(name).with_extension("md"),
                format!("# {name}\n\n12345"),
            )
            .unwrap();
        }
        let (mut titles, mut pages, mut after) = (Vec::new(), 0, None::<String>);
        loop {
            let read = page(&dir, &[], after.as_deref(), 15);
            let notes = read["notes"].as_array().unwrap();
            titles.extend(
                notes
                    .iter()
                    .map(|n| n["title"].as_str().unwrap().to_string()),
            );
            pages += 1;
            after = read["next"].as_str().map(str::to_string);
            if after.is_none() {
                break;
            }
        }
        assert_eq!((titles.join(" "), pages), ("a b c".into(), 2));
        fs::write(dir.join("a.md"), "é".repeat(MOST_OF_A_NOTE)).unwrap();
        let long = index(&dir, &[], None);
        assert!(long["notes"][0]["text"].as_str().unwrap().len() <= MOST_OF_A_NOTE);
        fs::remove_dir_all(&dir).unwrap();
    }
}
