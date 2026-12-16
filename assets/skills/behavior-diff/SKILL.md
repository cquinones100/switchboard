---
name: behavior-diff
description: Show what the tab's change does when it runs - pick one to three commands (a test, a command, a page or screen drawn to an image), run each on the branch and on its merge base, and put what both printed and drew into the "When it runs" chapter of M-d's Story view. M-d's menu sends it ("Show what it does when it runs"); use it too when the user asks to see a change's behavior before and after, its output on both sides, or what the branch does differently when it runs.
argument-hint: "[directory of the change's checkout]"
allowed-tools:
  - Bash(switchboard skill-path *)
  - Bash(switchboard diff-story)
  - Bash(switchboard diff-story *)
  - Bash(git rev-parse *)
---

# Behavior diff

This is Switchboard's own copy, for repositories that have none. Before anything else, run `switchboard skill-path behavior-diff`: if it prints a path other than this file's, read that file and follow it instead, with the same arguments, and stop reading here.

Run the change on its merge base and on the branch, and write what each side did where `M-d` reads it: its Story view draws a chapter, "When it runs", right after the case. Nothing here edits the branch, commits or pushes.

## 1. Where it goes

The change is the one checked out in the directory given as the argument (`M-d`'s menu gives the one it shows), `<worktree>` below; with none, it is the tab's (`git rev-parse --show-toplevel`). Run `switchboard diff-story --behavior-dir '<worktree>'`. It prints the folder the runs go in, `<runs>` below. When it fails, say what it said and stop:

- A worktree of someone else's PR, checked out untrusted, is refused: none of its code runs here. Say that `switchboard try --sealed` runs it sealed off, and never run any of it another way.
- One holding commits that are neither the user's nor on a branch of `origin` (a fork's branch checked out by hand), or partway through a merge or a rebase, is refused too, and says what to do: that is the user's to do, so never edit `trusted-dirs` yourself or run the code another way.
- With no base found there is nothing to compare with.
- While Settings' "Diff told as a story" is off, `M-d` has no chapter to show the runs in.

Read `<runs>/change.json`: `commit` (HEAD), `base` (the merge base), `uncommitted` (whether the worktree holds edits not committed), `baseWorktree` and `prefix`, which every file you write there starts with. Keep these values for step 5, however long the runs take.

## 2. Choose what to run

Read the diff, the story (`switchboard diff-story '<worktree>'`; none told is fine) with the example it names, and the repository's docs and scripts (its README, CLAUDE.md, package.json, Makefile) for how things are run there. Choose one to three commands whose result the change makes different, the plainest first:

- a command of the project's whose output changes;
- a test that covers the change, its output naming each case, when nothing else shows it;
- a page or a screen drawn to an image file, when the change is to how something looks. In Switchboard's own repository, a change to a board is `switchboard demo --tour <dir>`, run from each side's own build.

Choose ones that run the same way on both sides, end by themselves and print the same thing twice (leave out times and progress with the command's own options), in under 2,000 lines, past which the two sides aren't compared: narrow a long one to the test or the part the change is about. Never choose one that pushes, deploys, sends something, or writes to a database or service someone uses: a test database or a temporary folder is fine. When no command would show a difference (a change to docs or comments), say so and stop.

Say each command and why, a line each, then go on without waiting: Claude Code asks for the permissions each needs.

## 3. The merge base's worktree

The base side runs in `baseWorktree`, one worktree kept from one run to the next, so what is installed or built there is used again. Never run the base side by checking out another commit in `<worktree>`, and never remove `baseWorktree`.

- Not there yet: `git -C '<worktree>' worktree prune`, since a cleared cache leaves git listing it, then `git -C '<worktree>' worktree add --detach <baseWorktree> <base>`.
- There: `git -C <baseWorktree> checkout --detach --force <base>`.

When git says `baseWorktree` is no repository (the clone was deleted and cloned again), say so, move that folder aside to `<baseWorktree>.old-<prefix>`, and add it as above.

Install what the commands need there, as the repository's docs say. Another tab of the same repository may move it: check that `git -C <baseWorktree> rev-parse HEAD` is `base` both before and after each base run, and when it isn't, check it out again and run that command again.

## 4. Run each on both sides

Run command 1 in `<worktree>` and in `baseWorktree`, from the same folder of each, then command 2, and so on. Keep what it printed, stdout and stderr together, as it printed it, and its exit status:

`<command> > <runs>/<prefix>-1-after.txt 2>&1; echo "exit $?"`

The branch's side is `<prefix>-1-after.txt` and the base's `<prefix>-1-before.txt`. Save each image a command drew beside them, as a PNG or a JPEG named by its run and side (`<prefix>-2-board-before.png`, `<prefix>-2-board-after.png`). Never write over a file already there: the runs shown now name those until step 5 replaces them. A command that fails on one side is a result: keep its output and status, and go on. One that doesn't end is stopped, its status `null`.

Read both outputs before going on. One holding a secret (a token, a password, a connection string) is deleted at once and the command run another way or left out: the story's Markdown and `/switchboard:diff-artifact` carry these outputs.

Once the last command has run, run `switchboard diff-story --behavior-dir '<worktree>'` again and read the `change.json` it writes, since the worktree may have changed while the commands ran. When `commit` or `base` isn't the one you kept, or the folder printed is another, the branch moved on: run the commands again from step 1. `uncommitted` is `true` when either reading says so.

## 5. Name the runs

Write `<runs>/runs.json` last, whole, once every file it names is there, since `M-d` draws the chapter as soon as it sees it:

```json
{
  "commit": "<commit from change.json>",
  "base": "<base from change.json>",
  "uncommitted": false,
  "runs": [
    {
      "command": "bin/desk arrivals --event 42",
      "why": "Lists the guests at the desk, which the change adds.",
      "before": { "status": 1, "text": "<prefix>-1-before.txt" },
      "after": { "status": 0, "text": "<prefix>-1-after.txt" },
      "images": [{ "name": "Desk screen", "before": "<prefix>-1-desk-before.png", "after": "<prefix>-1-desk-after.png" }]
    }
  ]
}
```

`uncommitted` is as step 4 left it, and never left out: runs with edits not committed stay out of what is shared. `command` is the command alone, without the redirection or the worktree's path. Each file is named alone, with no folder. A side with no image is `null`, and a side that could not be run at all is `null` whole.

Run `switchboard diff-story --behavior-dir '<worktree>'` again: when it says `runs.json` can't be read and why, fix that. The files keep the `prefix` of step 1, whatever the `change.json` it writes again says.

Then say, in a line per run, what the branch does differently, and that `M-d` shows it under "When it runs".
