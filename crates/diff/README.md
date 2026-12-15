# switchboard-diff

## Why it exists

The diff is for understanding a change someone else wrote, and today that someone is mostly an AI. An AI's change runs long and says little about itself: it takes circuitous routes to its result, repeats code the repository already has, and does things its own way where the codebase has one. Read file by file, top to bottom, such a change asks you to rebuild its purpose from its parts.

So the diff tells the change as a story, outside in: it starts from what the person using the feature meets, and works down to the code that does it, every change of the diff placed in the one part of the story that explains it. What doesn't fit the story, and what an AI's change tends to get wrong, is shown apart rather than left for you to notice.

It runs in any terminal and any git repository, on its own. It is also [Switchboard](../../README.md)'s diff, `M-d` there ([Inside Switchboard](#inside-switchboard), below).

## What it shows

- **The case**, so you know what the change is for before reading any of it: the problem, Before and After for the person using it, an example from its own tests, the plan as one figure of its chapters and what each hands on to the next, then why, what instead and what to watch.

  ![The Story view of a change that exports a billing history as CSV: the outline of its three chapters beside the case, with its problem, Before and After, an example from its test, the plan and the habits found](../../docs/images/diff-story.png)
- **The chapters**, so a long change reads as a few steps in the order the case gives them, outside in: each with its claim, How and Why, what it decided and instead of what, what to watch, and its changes inline beneath it. Every change is in exactly one chapter, and the chapters' counts add up to the whole, so nothing hides between them.
- **The habits**, for what an AI's change takes at its word: once the story is told, and once you say yes ([Looking for habits](#looking-for-habits)), a second look reads the change against the rest of the repository and names, under each chapter, code that repeats code already there (Repeats), a much shorter way to the same result (Shorter), and a similar feature done another way (Departs), each with the places it found; the hunks no claim needs move to Could be cut.

  ![A chapter read in the column, its claim, how and why, its decision and what to watch, and under them Repeats naming the two places that work out the same date, above the route's code](../../docs/images/diff-chapter.png)
- **Also changed and Tests**, so the story's claims can't quietly leave work out: what no chapter explains is listed under Also changed, and the tests under Tests, with Go to its test from any change they cover. Generated files (lockfiles, built output, what `.gitattributes` marks `linguist-generated`) are left out and counted apart, and never in the diff Claude is given to tell the story.
- **The Diff view**, for when you want the change plain: the files in the order a reviewer reads them, each with its two sides side by side, syntax colors and the changed words marked, and no story over them.

  ![The Diff view of the same change: its four files listed, and the CSV helper's new code with syntax colors](../../docs/images/diff-view.png)

A change of more than 20 files or 1,500 changed lines is told by Sonnet, any other by Haiku. The story needs Claude Code; without it, or with "Diff told as a story" off, the diff shows the Diff view alone and sends nothing to Claude.

## Installing and running it

It comes with Switchboard: [install Switchboard](../../README.md#install), then run it in any terminal, in any git repository, with no workspace running:

```
switchboard diff [dir]                  # the branch against its pull request's base, else the default branch
switchboard diff --base origin/develop  # against another branch or commit, used as given, nothing fetched
switchboard diff --working [dir]        # the changes not yet committed, staged and not
```

It opens in the view used last, the Story view the first time a story is told: the case beside an outline of its chapters. In the outline `j` and `k` move and `Enter` reads the chosen one in the column, which holds one chapter at a time: moving, scrolling and `/` stop at its ends. `]` and `[` go chapter to chapter in either view, `{` and `}` (or the switcher at the top, a click and a Tab stop) between Story and Diff, `Tab` between the outline, the column and the switcher, and `Enter` on a change opens its menu (Go to its test, Show it in Diff, Copy its place, and in the workspace Paste into Claude's prompt), as it does on a line of a side (Go to its test, Copy its place, Copy a link on GitHub, Close its fold, Paste into Claude's prompt). `m` or `Shift-F10` anywhere opens the view's menu: the views, Tell it again and the copies, the story as Markdown among them. The column and a side read with a reader's Vim: its motions, search and `yy`, nothing that edits or marks. A right click opens the menu of what it lands on, and a drag selects and copies text. `Esc` goes back one level, `H` and `L` back and forward over a jump, `R` reads the change again, and `q` closes it. Each part has a footer of its keys, and `?` (or `F1` in a side and the column) opens a box of every key. [The diff alone](../../docs/guide.md#the-diff-alone) in Switchboard's guide describes the rest, and [Keys in the diff](../../docs/guide.md#keys-in-the-diff) lists every key.

`switchboard-diff` is the same program with nothing of Switchboard's around it, built from a clone of Switchboard for developing and testing the diff, with [rustup](https://rustup.rs):

```
cargo build --release -p switchboard-diff
target/release/switchboard-diff [--base <ref> | --working] [dir]
```

It knows no pull request, so it compares with the default branch, or the branch its own was cut from when it tracks one, tells its story through `claude -p` directly, and keeps its files in `~/.cache/switchboard-diff` and `~/.local/state/switchboard-diff`.

## Its settings

`switchboard diff` follows Switchboard's settings (Settings' Diff rows). `switchboard-diff` keeps its own in `~/.config/switchboard-diff/settings.json` (`SWITCHBOARD_DIFF_SETTINGS` names another file), apart from Switchboard's: `M-m`, its Settings button or Settings in its menu shows them, each turned on or off with `Enter` and written at once. "Diff told as a story" (`diff_story`) turns the story, and with it every request to Claude, on or off, and "Diff side by side" (`diff_side_by_side`) draws the Story view's changes side by side where they fit. The story is asked for as a change opens, so to send Claude nothing from the first run, write `{ "diff_story": false }` to that settings file before opening a repository.

## Looking for habits

The look for habits reads more than the change: Claude reads the rest of the repository, so the diff asks before it runs. Once a story is told, while the story is on, a box says what the look is and asks:

> Look for habits? After telling the story, Claude can read the rest of ~/code/web to find what an AI-written change tends to get wrong: code that repeats code already there, a much shorter way to the same result, a feature done differently from a similar one. It reads the repository's files with Read, Grep and Glob, and nothing outside it. Is ~/code/web code you trust?

"Yes, this once" looks for this story. "Always for this repository" looks, and keeps the repository's real path (its main clone's, so each of its worktrees counts) in `~/.local/state/switchboard-diff/trusted`, one a line, so it looks from then on without asking; remove its line to be asked again. "No" looks for nothing, and the case says so. `Enter`, `Esc`, a click outside and a closed input are No, so nothing reflexive sends your repository anywhere.

A branch with a commit beyond the default branch that someone else wrote or committed is never asked about, looked in or kept, even in a repository answered Always, unless Switchboard's `~/.config/switchboard/trusted-dirs` lists the worktree (`switchboard diff` reads it; `switchboard-diff` reads none of Switchboard's files): the case says "Not looked for: the branch has someone else's commits". Findings already kept for a story show without a question.

## What it sends

With "Diff told as a story" on, the committed diff and the commits' messages go to Claude (Haiku, or Sonnet for a large change, through `claude -p`) to tell the story, the uncommitted changes too only in a diff opened on them alone with `--working`. Once you say yes to its question, the look for habits reads the repository's files from the worktree as they are on disk, uncommitted edits and generated files included, with Read, Grep and Glob alone and `.git`, `.env` files and what git ignores denied. When no story could be told, ordering the files sends their paths and line counts alone. Turn "Diff told as a story" off to keep the diff on your computer.

## How it is built

Of Switchboard's crates it depends on four: `switchboard-plugin-api`, everything a plugin and the workspace say to each other, `switchboard-ui`, what everything draws with, `switchboard-vim`, the Vim its sides and column read with, and `switchboard-highlight`, the syntax colors it shares with Switchboard's code viewer. It never depends on `switchboard` itself, so the compiler keeps it out of the multiplexer. Everything it asks of the workspace is in [`src/host.rs`](src/host.rs). Its settings are declared in its manifest ([`src/lib.rs`](src/lib.rs)) with their names and descriptions, which its own settings view shows; Switchboard's Settings shows them from its own list, and a test there keeps the two the same. A program it runs (git, `claude`, your editor) is given its options as it starts, by flags or environment; it never edits that program's own config files.

## Inside Switchboard

In Switchboard the diff is the first plugin on Switchboard's plugin API ([`switchboard-plugin-api`](../plugin-api/src/lib.rs)). `M-d` opens the tab's branch against its pull request's base in the pane's place, and closes it again; it keeps its stories in Switchboard's folders and follows Switchboard's Settings, where "Model that tells the diff's story" picks Haiku or Sonnet another way.

- **`M-c` to Claude**, so a question about the change starts where you are in it: `M-c` pastes into the tab's Claude, unsent, what the cursor is on, with the chapter and claim it belongs to and the file and line as an `@path:line` mention.
- **When it runs**: "Show what it does when it runs" in the Story view's menu has the tab's Claude run the change on its merge base and on the branch (`/behavior-diff`), and a chapter after the case shows what each side printed, diffed by line, its exit status and its images. `switchboard-diff` alone has no Claude to ask, so it has no such option.
- **The story told ahead**: with Settings' "Diff story told ahead" on (the default), the workspace tells each tab's story as its branch gets a new commit and looks for its habits, sending the same as above without `M-d` being opened, so `M-d` opens on it at once. With "Diff story reads the tab's plan" on (off by default), the tab's plan note goes to Haiku too.
- **No question before the habits**: the workspace decides whose code a worktree holds itself. It looks in a worktree whose branch's commits beyond the default branch are all yours, or one listed in `~/.config/switchboard/trusted-dirs`, and never in someone else's pull request opened with `wtpr`, so read a pull request from someone you don't know there.

[The diff](../../docs/guide.md#the-diff) in Switchboard's guide describes it in the workspace.
