---
name: diff-artifact
description: Turn the tab's diff and the story M-d tells of it into one HTML page, every hunk in it as colored code, and publish it as a private Claude artifact, after checking it for what shouldn't leave the computer. Use when the user wants the diff's story as a page, a link, an artifact or something to open in a browser or share, even if they don't say "artifact" (for example "make a page of this change", "give me a link to the story").
allowed-tools:
  - Bash(switchboard skill-path *)
  - Bash(switchboard diff-story)
  - Bash(switchboard diff-story *)
  - Bash(switchboard show *)
  - Bash(git rev-parse *)
  - Bash(git branch --show-current)
  - Bash(gh pr view*)
---

# Diff artifact

This is Switchboard's own copy, for repositories that have none. Before anything else, run `switchboard skill-path diff-artifact`: if it prints a path other than this file's, read that file and follow it instead, with the same arguments, and stop reading here.

Make one page of the tab's change: the story `M-d` tells of it, page by page, with every hunk under the page it belongs to, and publish it with Claude Code's Artifact tool as a private artifact. The story is the diff's own, never one told here, and nothing leaves the computer before the user says yes to what the check in step 3 finds.

## 1. Read the story

Run `switchboard diff-story` in the tab (no directory: it reads the pane's, as `M-d` does). It prints the story as Markdown, from what the diff kept: under its title, a line saying when the story was told, by which model and at which commit (where one is kept), and when the command read the change and at which commit, "the same change" after the story's commit when it was told at another commit than the one read, which is no warning (the story still tells this change). The page says the same in the case's last line. When it prints "No story told for this change yet" or that `M-d` tells no story, say so in a line, tell the user to open `M-d` (and, for the second, turn the settings it names on) and come back, and stop: never tell a story of your own, and never write a page from the diff alone.

## 2. Draw the page

The page is the diff's Story view as `switchboard-diff` draws it alone, drawn by the diff's own code, never written by hand: its header line, the outline at the left, the case at the head of the column (its title on a header bar, then the problem, Before and After, the example, the plan, and why, instead, what to watch and the count of the story's habits, or that the look for them is running, was skipped or failed, in a box titled Decision), then, where `/behavior-diff` has run the change, "When it runs" (each command with why it was run, its exit status before and after and what both sides printed, diffed by line; the images it made are named, not shown), then each chapter under a header bar with its claim, How and Why in a box, its Decided, Instead and Watch in a Decision box with the habits found in it and the places they name, its Schema box where its hunks change a schema (a table for each table it adds, changes or drops, with each column's type, constraints and why), the figure of their references under a References bar, and every hunk inline under a Files bar, each file in a border of its own, as the view shows it (side by side, the words that changed in the stronger shade, while Settings' "Diff side by side", `diff_side_by_side`, is on; removed over added while it is off), Also changed, Could be cut and Tests among them, in the dark theme and the light, the page showing the one the reader's browser asks for. Never a link to GitHub or the PR in place of a hunk: every hunk is in the page.

Run `switchboard diff-story --html > <scratchpad>/diff-artifact-<branch>.html` in the tab (the session's scratchpad, never the repository; the branch from `git branch --show-current`). `--cols <n>` draws the whole page `<n>` columns wide (170 unless said), the outline and the column sharing them: the hunks are side by side with `diff_side_by_side` on once the column has 121 of them, so a page whose outline is wide, with long paths, needs more. The generated files the story leaves out (under Left out in the outline) have no hunks in the page; say so when the outline lists any. When the file doesn't start with `<!doctype html>` (in any case) it holds what the command said instead of a page (the change moved on and its story isn't told yet): say that line and stop, as in step 1.

## 3. Check it before it leaves the computer

Read the page saved in step 2 before publishing it, the very file that will be published, its text with the tags aside: the story, every committed hunk drawn cell by cell (what isn't committed is never in the page, and runs made with uncommitted edits are left out of it), and its header, which names the repository's directory from `~`. Read it for:

1. **The plan note's words.** Run `switchboard show @tab_plan_note`, and `switchboard show @tab_note` for the tab's note. When either names a note, read it (in `~/Notes/`, or `$NOTES_DIR`) and find the page's sentences that carry its words (the story may have been told from the plan, with Settings' `diff_story_plan` on). A note is the user's: quote each such sentence.
2. **Secrets and tokens in the hunks**: keys, tokens, passwords, connection strings, private keys, `.env` values.
3. **What the story's habits say of the rest of the repository.** A chapter's habits (Repeats, Shorter, Departs) each have a sentence, and Repeats and Departs name places as `path:line` with the line of code found there, which may be in a file the change doesn't touch; each hunk under Could be cut has its reason. The look that wrote them read the worktree as it was, uncommitted files included, though each quoted line is checked against the commit: read every habit's sentence, every quoted line and every reason to cut for the same secrets and tokens, and for anything else that shouldn't leave the computer with the page (an internal host, a person's name, a customer's, what a file not yet committed holds).
4. **What the change printed when it ran.** "When it runs" holds the commands and their output on both sides, which the repository's history never held: read every line of it for secrets and tokens, home paths, internal hosts, names and data of real people.

Show the user what was found, numbered, one line each with where it is in the page, or say that nothing was, and wait for their word. Publish only after their yes; take out or change what they ask first. A question unanswered is a no.

## 4. Publish

Publish the file with the Artifact tool, with a one-sentence `description` of the change, and give the user its link. It is private, as every artifact starts: never share it further, or with anyone, unless the user asks. Asked to change it later, edit the same file and publish it again to the same link.
