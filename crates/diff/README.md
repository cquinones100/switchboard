# switchboard-diff

A branch's changes as GitHub's "Files changed" shows them, side by side in your terminal: the changed files in reading order on the left, the chosen file's two sides on the right, with syntax colors and the changed words marked. With Claude Code installed, the change is told as a story, in chapters of pages, each page with why it is there, and as a map of which page builds on which, read from the page the change exists for down.

It is [Switchboard](../../README.md)'s diff (`M-d` there) as an app of its own. It runs in any terminal and any git repository, with no Switchboard running. It is also the first plugin on Switchboard's plugin API ([`switchboard-plugin-api`](../plugin-api/src/lib.rs)), which is how the workspace loads it.

## Build

The diff isn't released on its own: to use it outside Switchboard's workspace, run `switchboard diff [--base <ref> | --working] [dir]` ([Switchboard's guide](../../docs/guide.md#the-diff-alone)). `switchboard-diff` is built from a clone of Switchboard, for developing and testing the diff, with [rustup](https://rustup.rs):

```
cargo build --release -p switchboard-diff
install -m 755 target/release/switchboard-diff ~/.local/bin/
```

## Requirements

- git.
- A terminal that draws 256 colors. One that reports the mouse lets you click, scroll and select text.
- Claude Code (`claude` on your PATH, or in `~/.local/bin`), only for the story and the reading order of the files. Without it the files are listed by kind and nothing of the change is sent to Claude.

## Using it

```
switchboard-diff [dir]                  # the branch in dir (else here) against the default branch, or the branch it was cut from
switchboard-diff --base origin/develop  # against another branch or commit, used as given, nothing fetched
switchboard-diff --working [dir]        # the changes not yet committed, staged and not
```

The keys are Vim's, and the same as in Switchboard: [Keys in the diff](../../docs/guide.md#keys-in-the-diff) lists them. The cursor stays in the file it is in, stopping at its first and last lines: `]f` and `[f` go to the next file and the one before. `q` closes it; `Esc` never does, going back one level instead: from a side to the file list, and from the list to the Story view at the chosen file's chapter. A drag of the mouse selects text in the part of the screen it starts in and copies it when the button is let go, a side of the diff without its line numbers or the other side; a double click takes a word and a triple click a line. With the keys, `v` selects lines and `y` copies their text.

A change is told as a story and opens in the Story view: the case for it (the problem, Before and After, an example from its own tests, the plan as one figure of its chapters, why, what instead and what to watch) beside an outline of its chapters at the left, the chapters told first, then Also changed (what no chapter explains) and Tests, then the generated files left out. Every change is in one chapter, and the chapters' counts add up to the whole. `Enter` in the outline reads from there down one column: each chapter with its claim, How and Why, what it decided and instead of what, what to watch, and its changes inline, side by side where the column is at least 121 columns wide and `diff_side_by_side` is on, removed over added otherwise. `]` and `[` move chapter to chapter, `Tab` between the outline and the column, and `Enter` on a change opens its menu: Go to its test, Show it in Diff, or Copy its place. `t` on a chapter in the outline, or on a file in the Diff's list, goes to the test covering it. The Diff view is the change plain, the files in reading order; `m` opens a menu of the two views with Tell it again. Generated files (lockfiles, built output, and what `.gitattributes` marks `linguist-generated`) are never sent to Claude. A change of more than 20 files or 1,500 changed lines is told by Sonnet, any other by Haiku (`"diff_story_model": "haiku"` or `"sonnet"` in the settings picks one).

The first line of the screen is its header: its name, the repository and what the branch is compared with, and its version. Under it is a row of buttons, `←` and `→` first, back to where you were before a jump and forward again (`H` and `L`), then each pressing its keys in the file list, with Settings before Close, and at its right when the change was read and HEAD's commit then (`read 2:32 PM · a1b2c3d`), or, once a commit has moved the branch on since, "Out of date: now d4e5f6a · R reads it again". `m` in the file list, or a right click, opens a menu of the same.

## Settings

`M-m` (Alt-m), the Settings button, or "Settings" in the menu shows the diff's settings in its place: each option with its name, its key and whether it is on, the chosen one with its whole description and its default. `j` `k` or the arrows move, `Enter`, `Space` or a click on the chosen row turns it on or off, and `Esc`, `q` or `M-m` goes back to the diff.

| Option | Key | Default |
|---|---|---|
| Diff told as a story | `diff_story` | on |
| Diff side by side | `diff_side_by_side` | on |

A change is kept in `~/.config/switchboard-diff/settings.json`, the diff's own file, apart from Switchboard's (`SWITCHBOARD_DIFF_SETTINGS` names another): only what differs from its default is written, the version before is kept as `settings.json.bak`, and a file that doesn't read as JSON is never written over. The diff follows a change at once. You can edit the file by hand too. In Switchboard the same options are rows of its own Settings, kept in its own file.

## What it sends

With Claude Code installed, the committed diff and the commits' messages go to Claude (Haiku, or Sonnet for a large change, through `claude -p`) to tell the story, the uncommitted changes going too only in a diff opened on them alone with `--working`; when no story could be told, ordering the files sends their paths and line counts alone. To keep the diff on your computer, turn off "Diff told as a story" in its [settings](#settings). The story is asked for as a change opens, so to send Claude nothing from the first run, write them to `~/.config/switchboard-diff/settings.json` before opening a repository (comparing with a base it hasn't kept yet still fetches it from `origin`; `--base <ref>` or `--working` fetch nothing):

```json
{ "diff_story": false }
```

A `switchboard-diff` built from a clone before it had settings of its own read them from Switchboard's `~/.config/switchboard/settings.json`; it reads only its own file now, so write any of these you had set there into `~/.config/switchboard-diff/settings.json` before running it again, and `"diff_story": false` if you had turned off "Files in reading order" there, which kept it from asking Claude for an order.

## Alone and in Switchboard

It is the same program in both. Alone, it answers for the workspace itself:

| | Alone | In Switchboard |
|---|---|---|
| Compared with | The branch it tracks when that is another branch than its own (one cut from a feature branch), else the repository's default branch on `origin`, fetched first (else `main` or `master`) | The base of the branch's pull request, then the same |
| The story | Told by `claude -p` directly | The same, counted in the request audit, with the tab's plan note as context when you turn that on |
| Settings | Its own settings view (`M-m`), kept in `~/.config/switchboard-diff/settings.json` | Mission control's Settings, under Diff; `M-m` is the workspace's |
| The header and the Settings button | Its own | The workspace's tab header; no Settings button |
| Its files | `~/.cache/switchboard-diff` and `~/.local/state/switchboard-diff` | Switchboard's own cache and state |
| Copying | Through the terminal (OSC 52) | The desktop's clipboard too |
| The mouse pointer (a hand over what a click presses, the text beam over text, as the workspace does) | Set by the diff, in Ghostty and kitty | Shown by the workspace over the diff's pane |
| The pane beside it, a file opened below, a message in a box | Not there | The workspace's |
| Someone else's pull request | Read as your own code | A worktree opened untrusted is read as one: binary files as text, and no Claude started in it |

That last row matters: to read a pull request from someone you don't know, open it in Switchboard (`wtpr`, then `M-d`), not with `switchboard-diff` in its checkout.

## How it is built

Of Switchboard's crates it depends on three: `switchboard-plugin-api`, everything a plugin and the workspace say to each other, `switchboard-ui`, what everything draws with, and `switchboard-highlight`, the syntax colors it shares with Switchboard's code viewer. It never depends on `switchboard` itself, so the compiler keeps it out of the multiplexer. Everything it asks of the workspace is in [`src/host.rs`](src/host.rs). Its settings are declared in its manifest ([`src/lib.rs`](src/lib.rs)) with their names and descriptions, which its own settings view shows; Switchboard's Settings shows them from its own list, and a test there keeps the two the same. A program it runs (git, `claude`, your editor) is given its options as it starts, by flags or environment; it never edits that program's own config files.
