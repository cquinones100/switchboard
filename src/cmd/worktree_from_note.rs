//! `wt --note <note> --item <line>` (worktree_from_ticket.rs, which reads
//! the arguments and starts the work given there): a git worktree on a new
//! branch named after a checklist item of one of
//! your notes (the notes app's Markdown files, in `$NOTES_DIR` or
//! `~/Notes`), with Claude opened in it, told to work on the item and its
//! plan and to land it with /queue-and-clean once the work is done, as
//! `switchboard landing` says for the repository (src/repos.rs): straight
//! on the default branch, or through a PR. Ported from
//! `bin/worktree-from-note`.
//!
//! `<note>` is the note's path, absolute or within the notes directory,
//! ".md" optional; `<line>` is the item's line number in it, an unticked
//! `- [ ]` line of the note's top level. Its tab starts as every work tab
//! does (src/work/tab.rs), sharing with an issue's (worktree_from_issue.rs)
//! the target, what the branch records, and the push rule an autopilot tab's
//! Claude starts with (`make_worktree`, `after_claim`, `push_rule`).
//!
//! The note's checklist itself (its items, plans, claims and queue) is
//! src/tickets/notes.rs.
//!
//! A branch's item is kept by its note's stable ID (crates/notes/src/id.rs, the
//! note given one here when it has none), so a note renamed or moved, in
//! Notes or outside it, keeps its items' worktrees: the picker and the mode
//! still leave them out, and wt on one reuses its worktree. Claims from
//! before notes had IDs, by the note's path, are brought to IDs once per
//! repository (`id::migrate_claims`); one it can't place is listed, and
//! still read by path.
//!
//! `--target <branch>` cuts the item's branch from that branch and records
//! it as the one queue-and-clean lands on, so it is refused in a repository
//! that lands through PRs, whose PRs go to the default branch: the item
//! would land there, carrying the target's commits.

use std::fs;
use std::process::ExitCode;

use crate::autopilot::mode::Sources;
use crate::notes::id;
use crate::tickets::notes::{
    PLAN_LINK, TICKED, claim, held_by, item_block, items, note_file, plan_file, unticked,
    without_after,
};
use crate::work::tab::{
    after_claim, also_from_me, duplicates_first, hand_over, in_hands_free_tab, make_worktree,
    onto_words, push_rule, refused_by_source, refused_in_autopilot, say_facts, start_point,
    target_of,
};
use crate::worktree::{self, Given};

/// `made` is set once the item's worktree is made, which claims it.
pub(crate) fn run(
    given: &Given,
    note: &str,
    item: &str,
    made: &mut bool,
) -> Result<ExitCode, String> {
    refused_by_source(Sources::Note)?;
    let target = given
        .positional
        .first()
        .map(String::as_str)
        .unwrap_or(worktree::DEFAULT_WORKTREE_DIR);
    let given_dir = crate::notes::store::notes_dir();
    let dir = given_dir
        .canonicalize()
        .map_err(|_| format!("no notes directory at {}", given_dir.display()))?;
    let file = note_file(&dir, note)?;
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let text = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let lines: Vec<&str> = text.split('\n').collect();
    let number: usize = item
        .parse()
        .map_err(|_| format!("{name} has no line {item}"))?;
    let at = number.checked_sub(1).filter(|at| *at < lines.len());
    let Some(at) = at else {
        return Err(format!("{name} has no line {item}"));
    };
    let line = lines[at];
    if TICKED.is_match(line) {
        return Err(format!("line {item} of {name} is ticked already: {line}"));
    }
    let Some(first) = unticked(line) else {
        return Err(format!(
            "line {item} of {name} is not an unticked checklist item: {line}"
        ));
    };
    // Two items worded alike can't be told apart once one has a worktree.
    if lines
        .iter()
        .filter(|l| unticked(l).as_deref() == Some(&first))
        .count()
        > 1
    {
        return Err(format!(
            "{name} has more than one item reading \"{first}\": reword one first"
        ));
    }
    // An item whose After: line names one still open waits for it: asked
    // about, a closed input being no. Autopilot's queue leaves held items
    // out, so its tabs never come here with one.
    if let Some(other) = held_by(&text, number)
        && !open_anyway(&format!(
            "{first} waits on {other}, still open. Open it anyway? [Y/n]"
        ))
    {
        return Err(format!("{first} waits on {other}, still open"));
    }
    let block = item_block(&lines, at);
    let slug = worktree::slug_of(&first);
    if slug.is_empty() {
        return Err(format!(
            "the item's first line has nothing to name a branch after: {first}"
        ));
    }
    let branch = format!("note/{slug}");
    let root = worktree::repo_root().map_err(|e| e.to_string())?;
    // note-<slug>, the branch's name made flat, as wtb makes a branch's, so
    // a worktree of another branch named like the item is never this one's.
    let path = worktree::normalize(&root.join(target).join(format!("note-{slug}")));
    let title = lines[0]
        .strip_prefix('#')
        .unwrap_or(lines[0])
        .trim()
        .to_string();
    let title = if title.is_empty() {
        name.strip_suffix(".md").unwrap_or(&name).to_string()
    } else {
        title
    };
    let plan_name = PLAN_LINK
        .captures(&without_after(&block))
        .map(|m| m[1].to_string());
    let plan = plan_name.as_deref().and_then(|n| plan_file(&dir, n));

    let plan_fact = plan_name.as_ref().map(|n| match &plan {
        Some(p) => ("Plan", p.display().to_string()),
        None => ("Plan", format!("{n} (not found)")),
    });
    say_facts(
        &[("Note", title.clone()), ("Item", first.clone())]
            .into_iter()
            .chain(plan_fact)
            .chain([
                ("Branch", branch.clone()),
                ("Worktree", path.display().to_string()),
            ])
            .collect::<Vec<_>>(),
    );

    // Which item the branch is for, the note's ID (given one here when it
    // has none) and the item's first line, kept in its git config, so
    // another item whose first line slugs the same, in this note or another,
    // is refused rather than started inside this one's work, and the note
    // renamed or moved since is still the same note. The same first line in
    // another note is the same item, copied there: its worktree is taken
    // over and the claim moved to this note. Claims from before
    // notes had IDs, by the note's path, are brought to IDs once first.
    let unplaced = id::migrate_claims(&root, &dir);
    if !unplaced.is_empty() {
        eprintln!(
            "Couldn't find the note of these older claims, left as they were:\n{}",
            unplaced
                .iter()
                .map(|c| format!("  {c}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    let note_id =
        id::ensure_id(&file, &dir).map_err(|e| format!("couldn't give {name} its ID: {e}"))?;
    let relative = file
        .strip_prefix(&dir)
        .map(|r| r.to_string_lossy().into_owned())
        .unwrap_or_default();
    let identity = format!("{note_id}: {first}");
    let key = format!("branch.{branch}.wtnItem");
    let recorded = worktree::git(&root, &["config", "--get", &key]).unwrap_or_default();
    // A claim from before IDs that the migration couldn't place, its note
    // back at that path since, is this item's too, and is rewritten below.
    let by_path = recorded == format!("{relative}: {first}");
    let other_note = id::claim_of(&recorded).filter(|_| recorded != identity && !by_path);
    // The other note, found by its ID wherever it is now, its title and
    // whether it still has an unticked item reading `first`.
    let other_title = other_note.map(|(other_id, other_text)| {
        let found = id::find_by_id(other_id, &dir).map(|f| {
            let text = fs::read_to_string(&f).unwrap_or_default();
            let title = id::title_of(&text).unwrap_or_else(|| {
                f.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
            let open = items(&text).iter().any(|i| i.text == other_text);
            (title, open)
        });
        (other_text, found)
    });
    if let Some((other_text, found)) = &other_title
        && *other_text == first
    {
        let (from, open) = match found {
            Some((title, open)) => (title.as_str(), *open),
            None => ("a note no longer there", false),
        };
        let still = if open {
            format!("; it is still open in {from} too")
        } else {
            String::new()
        };
        eprintln!("Taking over {branch}, started from {from}{still}.");
    } else if !recorded.is_empty() && recorded != identity && !by_path {
        let other = match &other_title {
            Some((other_text, found)) => format!(
                "\"{other_text}\" in {}",
                found
                    .as_ref()
                    .map(|(title, _)| title.as_str())
                    .unwrap_or("a note no longer there")
            ),
            None => format!("\"{recorded}\""),
        };
        let refusal = format!(
            "{branch} is for another item: {other}.\n\
             Land or remove that worktree first, or, if the item was only reworded, tell git it is the same one:\n  \
             git config {key} '{}'",
            identity.replace('\'', r"'\''")
        );
        refused_in_autopilot(&format!("{branch} is for another item: {other}."));
        return Err(refusal);
    }
    let target = target_of(given, &root)?;
    let start = start_point(&root, target)?;
    let making = worktree::Making::before(&root, &path, &branch);
    make_worktree(
        &root,
        &path,
        &branch,
        "item",
        "wt",
        worktree::Start {
            at: Some(&start),
            tracks: None,
        },
    )?;
    *made = true;
    let recorded = (|| {
        // Without it the item looks unclaimed, and would be offered again.
        if !worktree::git_config(&root, &[&key, &identity]) {
            return Err(format!("could not record the item in git config ({key})"));
        }
        after_claim(&root, &branch, target)
    })();
    if let Err(e) = recorded {
        making.undo();
        return Err(e);
    }
    claim(&note_id, &first);

    let hands_free = in_hands_free_tab();
    let plan_words = match (&plan, &plan_name) {
        (Some(p), _) if hands_free => format!(
            "Its plan is {}: read it first. This tab is hands-free: where the plan or the item still marks a choice as needed, take the recommended option (else the plan's first), tick it in the plan with a `Decided hands-free: <choice>` line, then build it, as long as `switchboard show @autopilot_handsfree` still prints 1 when you decide (otherwise hands-free was turned off: ask me as usual). A choice that approves a design board (one naming a board, or waiting until it is reviewed) is never decided hands-free: ask it with `[always ask]` as the question's header. ",
            p.display()
        ),
        (Some(p), _) => format!(
            "Its plan is {}: read it first, and before building, ask me about any choice it still marks as needed. ",
            p.display()
        ),
        (None, Some(n)) => format!(
            "It links a plan, \"{n}\", that isn't in the notes directory: tell me before going on. "
        ),
        (None, None) if hands_free => {
            "It has no plan: read the code the item touches. This tab is hands-free: decide what it leaves open with the option you recommend, writing each decision as an indented `Decided hands-free: <question> → <choice>` line under the item in the note, then build it, as long as `switchboard show @autopilot_handsfree` still prints 1 when you decide (otherwise hands-free was turned off: ask me before building anything it leaves open). "
                .to_string()
        }
        (None, None) => {
            "It has no plan: read the code the item touches, and ask me before building anything it leaves open. "
                .to_string()
        }
    };
    let onto = onto_words(target);
    let mut prompt = format!(
        "Work on this checklist item from my note \"{title}\" ({}), line {item} there, as written:\n\n<item>\n{block}\n</item>\n\n{plan_words}{}{}\
         Commit the work on this worktree's branch, following the repository's CLAUDE.md, and don't push it or tick the item in the note. \
         When the work is done, say so in a line, then land it as /queue-and-clean does, which only I can start, so read the file `switchboard skill-path queue-and-clean` prints and follow it: it asks me before pushing, lands it and ticks the item, as `switchboard landing` says for the repository: straight on {onto}, with the steps it gives, or else through a PR it offers to open, landed the one way it names.",
        file.display(),
        duplicates_first(Some(&file)),
        check_first(hands_free),
    );
    also_from_me(given, &mut prompt);
    let settings = push_rule(&path, &root, &start, target);
    hand_over(given, &root, &path, &prompt, settings, Some(&making))
}

/// A yes/no question on the terminal, Enter being yes; no terminal, or one
/// closed, is no.
fn open_anyway(question: &str) -> bool {
    use std::io::{BufRead, Write};
    let Ok(tty) = fs::File::open("/dev/tty") else {
        return false;
    };
    eprint!("{question} ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    match std::io::BufReader::new(tty).read_line(&mut line) {
        Ok(0) | Err(_) => false,
        Ok(_) => matches!(line.trim().to_lowercase().as_str(), "" | "y" | "yes"),
    }
}

/// What Claude does before building, as `wt`'s prompt has it for a ticket:
/// an item can sit in a note while the code moves under it. A stale one stops
/// short of landing, so autopilot's tab, which runs `wt` too, waits on you
/// rather than building it; in a hands-free tab, one already done on the
/// target is ticked (`switchboard item-done --already-on`) and its tab freed instead, since nothing is left to
/// decide, and starting it there asked for its worktree's removal once done.
fn check_first(hands_free: bool) -> String {
    let done = if hands_free {
        "If it is already done on the branch it lands on, and `switchboard show @autopilot_handsfree` still prints 1 when you find it so (otherwise hands-free was turned off: tell me with the evidence and stop, as usual), land it as below without asking me, which finds the work already there, ticks the item with `switchboard item-done --already-on <that branch> --hash <short hash of the commit that did it> --says '<what it does now>'` and cleans up; what you built beyond what that branch has (a test, a doc) lands as the item's change instead. \
         If it no longer applies, tell me so with the evidence (the code, or the commit that did it) and stop there, without building, landing or ticking it, so I decide. \
         Starting this item hands-free is my ask to remove its worktree and branch once its work has landed: don't ask about that cleanup when nothing would be lost. "
    } else {
        "If it is already done or no longer applies, tell me so with the evidence (the code, or the commit that did it) and stop there, \
         without building, landing or ticking it, so I decide. "
    };
    format!("{CHECK_FIRST}{done}{THEN}")
}

const CHECK_FIRST: &str = "Before building, compare the item and its plan with the code as it is now: is it still needed, already done, or worth doing another way? ";

const THEN: &str = "Where the plan gets a detail wrong (a wrong type, the wrong file, a function that turns out to be unused), \
     build what the code actually needs rather than stopping to ask, then correct the plan so it matches what you built. \
     Stop and wait for my answer only for a change of scope: doing it another way, widening the work to another file, deleting a caller, changing an API. ";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hands_free_tab_ticks_an_item_already_done_and_frees_itself_where_another_stops() {
        let hands_free = check_first(true);
        assert!(hands_free.contains("If it is already done on the branch it lands on, and `switchboard show @autopilot_handsfree` still prints 1"));
        assert!(hands_free.contains("don't ask about that cleanup when nothing would be lost"));
        assert!(hands_free.contains("`switchboard item-done --already-on <that branch>"));
        assert!(!hands_free.contains("If it is already done or no longer applies"));
        let asking = check_first(false);
        assert!(
            asking.contains(
                "If it is already done or no longer applies, tell me so with the evidence"
            )
        );
        assert!(!asking.contains("tick it in the note"));
        for text in [hands_free, asking] {
            assert!(text.starts_with("Before building, compare"));
            assert!(text.ends_with("deleting a caller, changing an API. "));
        }
    }
}
