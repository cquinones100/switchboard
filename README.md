# Switchboard

A terminal workspace for working with coding agents, built around Claude Code. Every tab says what its agent is doing and whether it is waiting on you, one key takes you to the next one that needs you, and a ticket goes from idea to merged PR without leaving the keyboard.

Switchboard is its own terminal multiplexer: a server in the background owns every pane, so closing the terminal never stops an agent, and `switchboard` attaches to it again, as tmux did. The sidebar, mission control, the command palette, the PR and ticket views, a diff viewer that tells a change as a story and a notes app are built in. It is one program, `switchboard`.

![Switchboard with tabs in every state in the sidebar and a coding agent at work on a ticket](docs/images/main-screen.png)

It is opinionated: the defaults are how it is meant to be used, and Settings (`M-p`, then Settings) turns off the parts you don't want.

## What's in it

- **The sidebar** lists every tab grouped by what its Claude is doing (Needs you, Flagged, Working, Review, CI, Landing, Idle and more), and `M-a` goes to the next tab that needs you. Notifications collect what happened while you looked elsewhere.
- **Mission control** (`M-Space`) holds every view of your work and your day, in groups: Work (Tabs, Landing, Autopilot, Routines, Reopen), Code (PRs, tickets, CI), Day (Calendar, Reminders, Slack, the Linear Inbox, Notifications) and System (Usage, Resources, Settings, Keys).
- **From idea to merged change:** Notes is a Markdown notes app with Vim's editing; `/shape` turns an idea into a checklist item and a plan, a GitHub issue or a Linear ticket, wherever the repository keeps its work; `/wt` hands a tab the item, issue or ticket to build in a worktree of its own; the review loop has Codex or Claude review it until two rounds come back clean; and landing puts it on the default branch one change at a time.
- **Autopilot** works through a note's checklist on its own, several items at once: each tab builds its item, reviews it, tests it and lands it.
- **The diff** (`M-d`) shows a branch side by side with its story, and the PR and ticket views (`M-v`, `M-i`) show a branch's PR, with whether it can merge, and its Linear ticket or GitHub issue beside its tab.
- **Away from the computer:** the phone app (`switchboard phone`) serves your Claude tabs to your phone over your tailnet, their prompts as buttons and a push when one waits on you; routines run a prompt of yours on a schedule as a headless Claude; and the computer stays awake while agents work.

<p align="center"><img src="docs/images/phone.png" width="280" alt="The phone app's drawer on an iPhone, made-up tabs grouped under Needs you, Build failing and Working, four of them waiting on a question"></p>

## Requirements

- Linux on x86_64 (another architecture builds from source), or macOS on Apple silicon or Intel. On Linux it uses the desktop's keyring, notifications and idle time where there are any, and does without them where there aren't.
- [Claude Code](https://claude.com/claude-code), which the tabs run, 2.1.280 or later, which loads Switchboard as a plugin, and git.
- To install a release, OpenSSH's `ssh-keygen`, 8.1 or later, which the installer checks the release's signature with. macOS and most Linux distributions ship it; a minimal Linux image may need its OpenSSH client package.
- A terminal with 24-bit color. On a Mac, Option has to act as Alt, since every `M-` key is Alt (the macOS app needs nothing set): in Ghostty, `macos-option-as-alt = true`; in iTerm2, Settings, Profiles, Keys, "Left Option key: Esc+"; in Terminal, Settings, Profiles, Keyboard, "Use Option as Meta key". `switchboard setup` offers to set it in Ghostty, Terminal and iTerm2, and in Ghostty to send the Cmd keys Notes' easy mode reads. Pictures in notes need a terminal that draws kitty's graphics protocol, such as Ghostty or kitty, or one that draws sixel and says so when asked (Windows Terminal 1.22 or later, foot, WezTerm, xterm with sixel), for which the workspace draws them as sixel by default; for one that draws sixel but doesn't say, set Settings' "Image protocol" to sixel.

Nothing else has to be installed. The phone app alone needs [Tailscale](https://tailscale.com), on a Mac, with HTTPS certificates on for the tailnet, and the browser view (a web page, such as a Claude artifact, in the side panel; off by default) needs Google Chrome or Chromium, but in the macOS app, which draws the page itself. GitHub, Linear, the calendar, Slack and Codex each turn on a part of it when you have them; the [guide](docs/guide.md) says what each needs.

## Install

Each release carries its own installer, `install.sh`, signed with Switchboard's release key beside its archives. These lines download the newest release's into a new temporary folder with its signature, check the signature against the release key, `ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHk/NIR8Ueq68RDwrJ3vWpLvcNX85BrMHDf0UBVnk05B` (the one in [`src/update/release-signing-keys.pub`](src/update/release-signing-keys.pub)), show you the installer, and run it, each only when the one before it succeeded, in a subshell, so your shell stays in its folder. They are for bash or zsh (in fish, run `bash` first):

```
(dir=$(mktemp -d) && cd "$dir" &&
curl -fsSLO https://github.com/cquinones100/switchboard/releases/latest/download/install.sh &&
curl -fsSLO https://github.com/cquinones100/switchboard/releases/latest/download/install.sh.sig &&
echo 'switchboard-release namespaces="switchboard-installer" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHk/NIR8Ueq68RDwrJ3vWpLvcNX85BrMHDf0UBVnk05B' > allowed_signers &&
ssh-keygen -Y verify -f allowed_signers -I switchboard-release -n switchboard-installer -s install.sh.sig < install.sh &&
{ less install.sh || cat install.sh; } &&
sh install.sh)
```

`install.sh` finds the newest release when it runs, downloads its archive for this computer over HTTPS, refuses it unless it matches the SHA-256 published beside it and is signed with the release key (checked with OpenSSH's `ssh-keygen`, 8.1 or later, which macOS and Linux distributions ship), and puts `switchboard` in `~/.local/bin`, saying how to add that to your PATH when it isn't there; `SWITCHBOARD_VERSION=v<version>` installs that release instead. On a Mac it also installs the macOS app (below), checked the same way; `SWITCHBOARD_NO_APP=1` leaves it out.

Then set Switchboard up, as a step of its own, with the line the installer ends on (`~/.local/bin/switchboard setup`, or the folder `SWITCHBOARD_BIN_DIR` named). With `SWITCHBOARD_SETUP=1` set, `install.sh` runs it once installed.

The macOS app, `Switchboard.app` in `~/Applications`, is for macOS 14 or later on Apple silicon and Intel, signed and notarized by Apple. It opens the workspace in a window of its own, starting the server when none runs, with the same tabs a terminal shows, in a font you choose (JetBrains Mono, which it carries under the SIL Open Font License, until you do); a terminal can be attached at the same time. There Option is `M-` (`⌥D` for `M-d`) with nothing to set up, and the Cmd keys stay the Mac's (`⌘C`, `⌘W`); Settings' "The macOS app's M- key" makes `M-` Cmd instead (`⌘D`), Option then typing letters and a binding on a key every Mac app has gaining Ctrl (`⌃⌘C` for `M-c`); the menu bar lists every command with its key. [The guide](docs/guide.md#the-macos-app) says how to use it.

Or download a release yourself: each one on the repository's Releases page has `switchboard-<version>-<target>.tar.gz` for `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin` and `x86_64-apple-darwin`, with its `.sha256` and its signature, `.sig`, beside the release's `install.sh`. To check the signature, put the key from [`src/update/release-signing-keys.pub`](src/update/release-signing-keys.pub) in a file as `switchboard-release namespaces="switchboard-release" ssh-ed25519 <key>` and run `ssh-keygen -Y verify -f <that file> -I switchboard-release -n switchboard-release -s <archive>.sig < <archive>`. Unpack it, put `switchboard` on your PATH, and run `switchboard setup`.

Or build it from a clone, with [rustup](https://rustup.rs) and a C compiler (the Rust it needs is pinned in `rust-toolchain.toml`, which rustup installs):

```
git clone https://github.com/cquinones100/switchboard.git
cd switchboard
cargo build --release
install -m 755 target/release/switchboard ~/.local/bin/
switchboard setup
```

Then start it:

```
switchboard
```

The diff runs on its own too, in any terminal and any git repository, as `switchboard diff [--base <ref> | --working] [dir]`. Run outside the workspace it follows Switchboard's settings, keeps its stories in Switchboard's folders, and leaves out what needs the workspace: `M-c` to Claude, the tab's note and plan, and the story told ahead. It asks before it looks for a story's habits, which sends the repository's files to Claude, and never looks on a branch with someone else's commits unless `trusted-dirs` lists the worktree ([the diff alone](docs/guide.md#the-diff-alone)).

The notes app is also an app of its own, `switchboard-notes`, for any terminal with no Switchboard running ([its README](crates/notes/README.md)):

```
(dir=$(mktemp -d) && cd "$dir" &&
curl -fsSLO https://github.com/cquinones100/switchboard/releases/latest/download/install.sh &&
curl -fsSLO https://github.com/cquinones100/switchboard/releases/latest/download/install.sh.sig &&
echo 'switchboard-release namespaces="switchboard-installer" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHk/NIR8Ueq68RDwrJ3vWpLvcNX85BrMHDf0UBVnk05B' > allowed_signers &&
ssh-keygen -Y verify -f allowed_signers -I switchboard-release -n switchboard-installer -s install.sh.sig < install.sh &&
{ less install.sh || cat install.sh; } &&
sh install.sh --notes)
```

`switchboard setup` puts in place what Claude Code needs for the workspace. It asks before it changes anything, and run again changes only what isn't in place (`switchboard setup --check` only says what would change):

- **A Claude Code plugin** (`~/.local/share/switchboard/claude/plugin`) holds Switchboard's hooks, which tell each tab what its Claude is doing, its instructions, its statusline and the skills that ship with it (`/wt`, `/wtpr`, `/shape`, `/review-loop` and the rest). Only the Claude in Switchboard's panes loads it, so Claude elsewhere stays as you set it up.
- **Your `~/.claude` stays yours.** Nothing of Switchboard's goes in it; setup only takes out the hooks, statusline, skills and CLAUDE.md import an earlier version put there. Each skill allows the commands it runs itself, and the plugin lets the few Switchboard commands its instructions use run without asking, and keeps Claude only from merging a PR or pushing to the default branch where the repository's way to land (Settings' Repositories) doesn't land that way; what else Claude may read or run is your own settings' to decide.
- **Where the plugin can't load** (Claude Code older than 2.1.280, or your organization's managed settings setting `disableSideloadFlags`), setup says so, and the Claude in Switchboard's panes runs without it.
- **Your terminal and tools:** it offers to make Option act as Alt in a Mac's terminal (in Ghostty, with Notes' easy mode's Cmd keys), and lazygit in a pane's place gets Switchboard's settings at launch, layered under your config, which is never written.
- **What's missing:** it lists the optional parts not set up (the GitHub and Linear sign-ins, Chrome, ffmpeg, Codex and the rest), each with what it is for.

## First keys

`M` is Alt (Option on a Mac, or Cmd in the macOS app if you set it so), and a capital letter is with Shift: `M-N` is Alt+Shift+n.

| Key | What it does |
|---|---|
| `M-a` | Go to the next tab that needs you, then the Build failing ones |
| `M-O` | Go to the notifications |
| `M-j` | Find a tab by its name or what its panes show |
| `M-{` `M-}`, `M-1` … `M-9` | Back or forward through the tabs and views you visited, or a tab by its number (`M-1` then `6` for tab 16) |
| `M-t` | New tab, in a directory you pick |
| `M-T` | Reopen the tab you closed last |
| `M-s` | Into the sidebar and back out |
| `M-S` | Turn the sidebar off in every tab, or back on |
| `M-c` | Into the pane running the tab's agent; from the diff, with what its cursor is on pasted into Claude's prompt |
| `C-M-u` `C-M-d` | Scroll Claude's conversation back or forward a page |
| `M-m` | Open or close the tab's behavior map, with Settings' "Behavior map" on |
| `M-g` | Show the pictures the tab's Claude showed you, in the side panel, or give the keys back to the pane |
| `M-k` | List the tab's Claude artifacts, newest first, and open the one chosen in the browser view beside the pane, with Settings' "Browser view" on |
| `M-C` | Talk to the coordinator, a Claude of its own outside the tabs (Settings' Coordinator) |
| `M-Left` `M-Down` `M-Up` `M-Right` | To the pane on that side |
| `M-H` `M-J` `M-K` `M-L` | Split the pane to that side |
| `M-w` | Close the pane, asking first when something runs in it; from the tab's Claude pane, its one pane or its sidebar row, close the tab |
| `M-f` | Flag the tab, filing it under Flagged below Needs you |
| `M-Space` | Mission control |
| `M-p` | Find any command by what it does |
| `M-b d` | Detach, leaving everything running; `switchboard` attaches again |

`M-b` is the prefix for the rest, and `M-/` (or `M-b ?`) lists every key. Tips in the top-right corner teach the others the first time each would help. Menus and questions take a click too, and a click outside a box closes it.

Vim's keys are the default in Notes and the diff, and you don't need to know them: Notes has a toolbar over each note, and Settings' Easy mode lets Shift-arrows and the mouse select, typing replace a selection, and gives the diff a row of buttons for its keys.

The PR, ticket and link views read with Vim's keys too, read-only (`w`, `/`, `v` and `y` to copy what you select), and `M-p`'s "Open a file from this pane in the side panel" lists the files the pane names, newest first (`src/main.rs:42` opens at line 42), and opens the one you pick beside it, read-only with Vim's keys and the diff's colors, following Claude's edits to it; `q` closes it.

## Staying up to date

A release keeps itself current: each time you attach, and hourly after that, the server looks for a newer release and offers it in a box, which downloads it, checks it, puts it in place of the binary and runs `switchboard setup` for what it brings, then offers to restart the workspace on it, which keeps every tab and what runs in it (`switchboard upgrade`). `switchboard update` does the same from a shell, and `M-p`'s "Update Switchboard" any time; each updates the macOS app too, where it is installed, and the restart opens it again on the new build. A binary you built is left to you: `git pull`, `cargo build --release` and `switchboard setup` again. The skills, hooks and Switchboard's part of CLAUDE.md are compiled into the binary, and a build from a clone reads them from the clone's `assets/` first while it is there, so a skill or instruction that lands there is live within seconds, with no rebuild (Settings' "Skills and instructions from the clone", `assets_from_checkout`, off has every build use what it carries); the server writes a new build's plugin as it starts, and the first time it does, takes out of `~/.claude` what an earlier version put there; `switchboard setup` says what it did.

## Making it yours

![Mission control's Settings view, its categories and your files beside the options of This computer](docs/images/settings.png)

Settings, in mission control's System group (`M-Space`, or `M-p` then Settings), lists every option by category, each with what it does and its default, and every file of your own beside them. Enter changes one, `/` searches them all, and the views, background lookups and services that have a switch are turned off there. What you change is kept in `~/.config/switchboard/`, which an update writes to only to take out a setting it removed or turn a value an earlier version saved into today's, keeping the version before as `settings.json.bak`, and, once, to carry this computer's own settings into a file of its own; the [guide](docs/guide.md) lists each file. To keep those files in a git repository of yours, turn on Settings' "Your files from a git repository" and name it in `files.json`: they are then read from a clone of it, pulled every ten minutes and pushed as they change, while `files.json`, `trusted-dirs`, `repos.json`, `sidebar-plugins/`, `slack-relay.json`, `linear.json`, `oncall.json`, `oncall-rules.md`, `slack-updates.json`, `autopilot-claim.json`, `phone.json`, `secrets.json` and `leak-check.txt` stay on the computer, as do the settings Settings lists under This computer, which each computer keeps in its own `settings.json`.

## More

[docs/guide.md](docs/guide.md) describes every feature, key and command, and [the design site](https://cquinones100.github.io/switchboard/design/) shows the design of UX 2.0, board by board ([its list](docs/design/README.md)). [ARCHITECTURE.md](ARCHITECTURE.md) describes the code, and [CLAUDE.md](CLAUDE.md) how it is worked on.

## Contributing

Pull requests are welcome. Every change reaches `main` through one, merged once its CI passes (formatting and clippy; the tests run on `main` once an hour, on Linux and macOS, and on a PR labeled `full tests`). One from a fork is reviewed before any of its code runs on a maintainer's computer: it is checked out where no git hook, Claude session or setup of its own runs, what in it runs without being asked (git's hooks, setup, Claude's settings and skills, build scripts, crates) is read first, it is reviewed from outside its worktree, and it is tried in a sealed `switchboard try` that can't reach the maintainer's files, credentials or network. See `wtpr --untrusted`, `switchboard pr-risk` and `switchboard try --sealed` in [the guide](docs/guide.md#someone-elses-pr).

## License

Switchboard is released under the [MIT license](LICENSE).
