---
paths:
  - ".githooks/**"
  - ".claude/hooks/**"
  - ".claude/settings.json"
  - "src/cmd/codex_review.rs"
  - ".claude/skills/push-unreviewed/**"
---

# The push review's hooks

`.githooks/pre-push` refuses a push to `main` that `/review-loop` hasn't found clean ("Pushing", in CLAUDE.md), which guards a push straight to `main` by an admin and nothing else. It runs only where the clone's `core.hooksPath` points at its `.githooks` by its full path, so run `git config core.hooksPath "$PWD/.githooks"` at the top of every new clone, and once in a clone set up with the relative `.githooks` this once said. The full path because git reads a relative hooks path from the top of the worktree a command runs in: in a worktree on someone else's branch (a fork's PR opened `wtpr --trusted`) a relative one runs the hooks that branch carries, on your next checkout, commit or push there, where the full path runs the main clone's own; a worktree `wtpr --untrusted` makes has hooks off in its own config whatever this says. The hook asks `switchboard` (the one on the PATH, else the build of the clone the hook is in, never the worktree's) for the `review_before_push` setting and the reviewed patch.

This repository's `.claude/settings.json` runs `.claude/hooks/enforce-push-review.sh`, which refuses `git push --no-verify`, a push that names `hooksPath`, `switchboard setting review_before_push` with a value, and a command that finds or writes the review's record (`review-loop-clean`, `review-loop-streak`), and `.claude/hooks/enforce-git-hooks-run.sh`, which refuses `git commit --no-verify` (or `-n`) and any change to `core.hooksPath` (`git -c`, `--config-env`, `GIT_CONFIG_KEY_<n>`, `GIT_CONFIG_PARAMETERS`, `git config`), before every command, so they apply to any Claude working here and nowhere else. Both run from the main clone (`${CLAUDE_PROJECT_DIR%/.claude/worktrees/*}`), never a worktree's copy, so they keep running in a session whose worktree a landing removed, and a branch can't run its own version of them. Both read every line of a command, and refuse when `jq`, which they read Claude Code's JSON with and a clone working on Switchboard needs, is missing or the JSON can't be read. The same file denies Claude's Edit and Write on `.githooks/`, `.claude/hooks/`, itself and the review's record. The record is `switchboard codex-review`'s to write, after two clean rounds of the same commit and base, the second its confirmation round; the skills read it with `codex-review --recorded` and move it to a squashed commit of the same tree with `--record-squash`. `.claude/settings.local.json` is each clone's own and ignored, never tracked, since what it allows would reach every clone.
