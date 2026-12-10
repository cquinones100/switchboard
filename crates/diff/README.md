# switchboard-diff

## Why it exists

The diff is for understanding a change someone else wrote, and today that someone is mostly an AI. An AI's change runs long and says little about itself: it takes circuitous routes to its result, repeats code the repository already has, and does things its own way where the codebase has one. Read file by file, top to bottom, such a change asks you to rebuild its purpose from its parts.

So the diff tells the change as a story, outside in: it starts from what the person using the feature meets, and works down to the code that does it, every change of the diff placed in the one part of the story that explains it. What doesn't fit the story, and what an AI's change tends to get wrong, is shown apart rather than left for you to notice.

It is [Switchboard](../../README.md)'s diff, `M-d` there, and the first plugin on Switchboard's plugin API ([`switchboard-plugin-api`](../plugin-api/src/lib.rs)), which is how the workspace loads it.

## What it shows

- **The case**, so you know what the change is for before reading any of it: the problem, Before and After for the person using it, an example from its own tests, the plan as one figure of its chapters and what each hands on to the next, then why, what instead and what to watch.

  ![The Story view of a change that exports a billing history as CSV: the outline of its three chapters beside the case, with its problem, Before and After, an example from its test, the plan and the habits found](../../docs/images/diff-story.png)
- **The chapters**, so a long change reads as a few steps in the order the case gives them, outside in: each with its claim, How and Why, what it decided and instead of what, what to watch, and its changes inline beneath it. Every change is in exactly one chapter, and the chapters' counts add up to the whole, so nothing hides between them.
- **The habits**, for what an AI's change takes at its word: once the story is told, a second look reads the change against the rest of the repository and names, under each chapter, code that repeats code already there (Repeats), a much shorter way to the same result (Shorter), and a similar feature done another way (Departs), each with the places it found; the hunks no claim needs move to Could be cut.

  ![A chapter read in the column, its claim, how and why, its decision and what to watch, and under them Repeats naming the two places that work out the same date, above the route's code](../../docs/images/diff-chapter.png)
- **Also changed and Tests**, so the story's claims can't quietly leave work out: what no chapter explains is listed under Also changed, and the tests under Tests, with Go to its test from any change they cover. Generated files (lockfiles, built output, what `.gitattributes` marks `linguist-generated`) are left out and counted apart, and never in the diff Claude is given to tell the story.
- **The Diff view**, for when you want the change plain: the files in the order a reviewer reads them, each with its two sides side by side, syntax colors and the changed words marked, and no story over them.

  ![The Diff view of the same change: its four files listed, and the CSV helper's new code with syntax colors](../../docs/images/diff-view.png)
- **`M-c` to Claude**, so a question about the change starts where you are in it: in the workspace, `M-c` pastes into the tab's Claude, unsent, what the cursor is on, with the chapter and claim it belongs to and the file and line as an `@path:line` mention.

A change of more than 20 files or 1,500 changed lines is told by Sonnet, any other by Haiku (Settings' "Model that tells the diff's story" picks another). The story needs Claude Code; without it, or with Settings' "Diff told as a story" off, the diff shows the Diff view alone and sends nothing to Claude.

## Using it

In Switchboard, `M-d` opens the tab's branch against its pull request's base in the pane's place, in the view used last, the Story view the first time a story is told: the case beside an outline of its chapters. In the outline `j` and `k` move and `Enter` reads from there down one column; `]` and `[` go chapter to chapter in either view, `{` and `}` (or the switcher at the top, a click and a Tab stop) between Story and Diff, `Tab` between the outline, the column and the switcher, and `Enter` on a change opens its menu (Go to its test, Show it in Diff, Copy its place). `m` in the outline or the file list, or `Shift-F10` anywhere (where `m` in the column sets a Vim mark), opens the diff's menu: the views, Tell it again and the copies, the story as Markdown among them. `Esc` goes back one level, `H` and `L` back and forward over a jump, `R` reads the change again, and `q` closes it. Each part has a footer of its keys, and `?` (or `F1` in a side and the column) opens a box of every key.

[The diff](../../docs/guide.md#the-diff) in Switchboard's guide describes the rest, and [Keys in the diff](../../docs/guide.md#keys-in-the-diff) lists every key.

## Installing

It comes with Switchboard: [install Switchboard](../../README.md#install) and `M-d` opens it, or run `switchboard diff [--base <ref> | --working] [dir]` in any terminal and any git repository ([the diff alone](../../docs/guide.md#the-diff-alone)), which leaves out what needs the workspace: `M-c`, the tab's plan note, the story told ahead and the look for habits.

### Running it alone, for development

`switchboard-diff` is the same program with no workspace around it, built from a clone of Switchboard for developing and testing the diff, with [rustup](https://rustup.rs):

```
cargo build --release -p switchboard-diff
target/release/switchboard-diff [dir]                  # the branch against the default branch, or the branch it was cut from
target/release/switchboard-diff --base origin/develop  # against another branch or commit, used as given, nothing fetched
target/release/switchboard-diff --working [dir]        # the changes not yet committed, staged and not
```

Alone, it knows no pull request, tells its story through `claude -p` directly, keeps its own settings in `~/.config/switchboard-diff/settings.json` (`M-m` shows them; `SWITCHBOARD_DIFF_SETTINGS` names another file) and its files in `~/.cache/switchboard-diff` and `~/.local/state/switchboard-diff`, and leaves out what needs the workspace: `M-c`, the tab's plan note and the look for habits. It has no list of trusted directories either, so it reads any repository as your own code: to read a pull request from someone you don't know, open it in Switchboard (`wtpr`, then `M-d`), which reads it untrusted. The story is asked for as a change opens, so to send Claude nothing from the first run, write `{ "diff_story": false }` to that settings file before opening a repository.

## What it sends

With "Diff told as a story" on, the committed diff and the commits' messages go to Claude (Haiku, or Sonnet for a large change, through `claude -p`) to tell the story, the uncommitted changes too only in a diff opened on them alone with `--working`, and the look for habits reads the repository's files from the worktree as they are on disk, uncommitted edits and generated files included, with Read, Grep and Glob alone and `.git`, `.env` files and what git ignores denied. With Settings' "Diff story reads the tab's plan" on (off by default), the tab's plan note goes to Haiku too. When no story could be told, ordering the files sends their paths and line counts alone. With Settings' "Diff story told ahead" on (the default), the workspace tells each tab's story as its branch gets a new commit and looks for its habits, sending the same without `M-d` being opened. Turn "Diff told as a story" off to keep the diff on your computer.

## How it is built

Of Switchboard's crates it depends on three: `switchboard-plugin-api`, everything a plugin and the workspace say to each other, `switchboard-ui`, what everything draws with, and `switchboard-highlight`, the syntax colors it shares with Switchboard's code viewer. It never depends on `switchboard` itself, so the compiler keeps it out of the multiplexer. Everything it asks of the workspace is in [`src/host.rs`](src/host.rs). Its settings are declared in its manifest ([`src/lib.rs`](src/lib.rs)) with their names and descriptions, which its own settings view shows; Switchboard's Settings shows them from its own list, and a test there keeps the two the same. A program it runs (git, `claude`, your editor) is given its options as it starts, by flags or environment; it never edits that program's own config files.
