// Switchboard's permissions in its panes, written into its plugin by
// `switchboard setup` (src/setup/permissions.rs, from
// src/setup/permissions.js). Claude Code reads permission rules from its
// settings files alone, and this plugin writes none, so this hook on
// Claude Code's own permission decision (tool.check) does two things, for
// the Claude sessions that load the plugin, the ones in Switchboard's panes:
//
// - ALLOW: the few of Switchboard's own commands its instructions have
//   Claude run on any turn (switchboard tabs, show, set, ...), and the
//   landing's own, switchboard land-lock open-pr and item-done, which
//   queue-and-clean runs on a turn that read its skill rather than started
//   it, each only with the options it gives them (SHAPES). Only one
//   simple command, with no operator, redirect, expansion or line break,
//   and only when Claude Code's own verdict is the plain ask it gives a
//   call no rule decided, so a deny or ask rule of yours, a hook's ask, a
//   check of its own (a read outside the working directories) or an
//   organization's limit still decides. The rest of Switchboard's rules are
//   its skills' own, in each skill's allowed-tools.
// - REFUSE: what the repository's way to land (`switchboard landing`)
//   forbids, whatever the verdict: `gh pr merge` where GitHub doesn't
//   merge its PRs, and a push to its default branch, which every way
//   lands on through a PR, naming the way and Settings' row that sets it.
//   Everything else, a .env file or git pull among it, is for the person's
//   own settings and Claude Code to decide.
//
// The allow list is assets/claude-settings.json's rules, filled in below
// as the plugin is written. Settings' pane_permissions off leaves every
// call to Claude Code.

const ALLOW = [];

const SETTING = 'pane_permissions';

// One simple command's words, or null when it is anything else: an
// operator, a redirect, an expansion, a substitution, an escape, a glob, a
// comment, a line break. Single quotes are taken as written; double quotes
// may hold nothing the shell would expand; outside quotes a backslash may
// stand only before a single quote, as `'it'\''s'` writes an apostrophe.
export function words(command) {
  const out = [];
  let word = null;
  let quote = null;
  let escaped = false;
  for (const c of String(command).trim()) {
    if (escaped) {
      if (c !== "'") return null;
      word = (word ?? '') + c;
      escaped = false;
    } else if (quote === "'") {
      if (c === "'") quote = null;
      else if (c === '\n') return null;
      else word += c;
    } else if (quote === '"') {
      if (c === '"') quote = null;
      else if ('$`\\!\n'.includes(c)) return null;
      else word += c;
    } else if (c === ' ' || c === '\t') {
      if (word !== null) out.push(word);
      word = null;
    } else if (c === "'" || c === '"') {
      quote = c;
      word = word ?? '';
    } else if (c === '\\') {
      escaped = true;
    } else if (/[A-Za-z0-9_@%+=:,.\/-]/.test(c)) {
      word = (word ?? '') + c;
    } else {
      return null;
    }
  }
  if (quote !== null || escaped) return null;
  if (word !== null) out.push(word);
  return out;
}

// A rule `Bash(<command>)` as the words it starts with and what may follow
// them, as Claude Code reads the rule: nothing, one word or more (` *`), or
// the rest of the last word and anything after (`*`).
function bashRule(rule) {
  const m = /^Bash\((.+)\)$/.exec(rule);
  if (!m) return null;
  let text = m[1];
  let more = 'none';
  if (text.endsWith(' *')) {
    text = text.slice(0, -2);
    more = 'words';
  } else if (text.endsWith('*')) {
    text = text.slice(0, -1);
    more = 'prefix';
  }
  const start = words(text);
  return start && start.length > 0 ? { rule, start, more } : null;
}

function fits({ start, more }, w) {
  if (w.length < start.length) return false;
  const last = start.length - 1;
  for (let i = 0; i <= last; i++) {
    const ok = more === 'prefix' && i === last ? w[i].startsWith(start[i]) : w[i] === start[i];
    if (!ok) return false;
  }
  const rest = w.length - start.length;
  return more === 'none' ? rest === 0 : more === 'words' ? rest > 0 : true;
}

const ALLOWED = ALLOW.map(bashRule).filter(Boolean);

// The landing's commands as queue-and-clean gives them: the options each
// takes, those that take a value and those that don't, and nothing else.
// item-done's worktree as a word of its own and --checked-in, whose branch
// it takes on trust, are left to Claude Code, so the hook never lets it
// remove another worktree or one whose work is on no remote.
const SHAPES = [
  {
    start: ['switchboard', 'item-done'],
    values: ['--says', '--hash', '--already-on', '--merged-pr-head'],
    switches: ['--without-asking', '--close-issue'],
  },
  // Read alone: `--start`, which keeps a way on the branch, is
  // queue-and-clean's own.
  {
    start: ['switchboard', 'landing'],
    values: [],
    switches: ['--json'],
  },
  {
    start: ['switchboard', 'land-lock', 'open-pr'],
    values: ['--title', '--body-file'],
    switches: [],
  },
];

function asGiven(w) {
  const shape = SHAPES.find(({ start }) => start.every((s, i) => w[i] === s));
  if (!shape) return true;
  for (let i = shape.start.length; i < w.length; i++) {
    if (shape.switches.includes(w[i])) continue;
    if (!shape.values.includes(w[i]) || i + 1 >= w.length) return false;
    i++;
  }
  return true;
}

// Whether a shell command is one of the allowed commands, alone.
export function allows(command) {
  const w = words(command);
  return w !== null && asGiven(w) && ALLOWED.some((r) => fits(r, w));
}

// What may stand before a command's program.
const BEFORE = new Set(['sudo', 'env', 'command', 'exec', 'nice', 'time', 'xargs']);

const last = (path) => String(path).replace(/\/+$/, '').split('/').pop();

// The command with what quotes or a backslash keep from the shell made
// part of the word it is in: a quoted or escaped operator or space becomes
// `_`, so `git push origin 'a;b' main` is one command of four
// words, as the shell runs it. Read in one pass, as the shell reads quotes
// and escapes together: a backslash escapes outside quotes, and inside
// double quotes only before `"`, `\`, `$`, a backtick and a line break; a
// backslash and a line break go, joining the lines, as the shell takes them.
function masked(s) {
  const kept = (c) => (/[;&|()`\s]/.test(c) ? '_' : c);
  let out = '';
  let quote = null;
  const chars = [...String(s)];
  for (let i = 0; i < chars.length; i++) {
    const c = chars[i];
    if (quote === "'") {
      if (c === "'") quote = null;
      else out += kept(c);
    } else if (c === '\\' && i + 1 < chars.length && (quote === null || '"\\$`\n'.includes(chars[i + 1]))) {
      const next = chars[++i];
      if (next !== '\n') out += kept(next);
    } else if (quote === '"') {
      if (c === '"') quote = null;
      else out += kept(c);
    } else if (c === "'" || c === '"') {
      quote = c;
    } else {
      out += c;
    }
  }
  // A redirect's ampersand (`2>&1`, `&>file`) runs no command after it.
  return out.replace(/([<>])&/g, '$1_').replace(/&>/g, '_>');
}

// Where each command of a line starts and ends: the spans between operators
// outside quotes (`;`, `|`, `&` but a redirect's, a line break).
function commands(s) {
  const spans = [];
  let quote = null;
  let from = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (quote === "'") {
      if (c === "'") quote = null;
    } else if (c === '\\') {
      i++;
    } else if (c === '"') {
      quote = quote === '"' ? null : '"';
    } else if (c === "'" && quote === null) {
      quote = "'";
    } else if (quote === null && (';|\n'.includes(c) || (c === '&' && s[i - 1] !== '>' && s[i - 1] !== '<' && s[i + 1] !== '>'))) {
      spans.push([from, i]);
      from = i + 1;
    }
  }
  spans.push([from, s.length]);
  return spans;
}

// Whether the character at `at` is inside quotes, as the shell reads them.
function quotedAt(s, at) {
  let quote = null;
  for (let i = 0; i < at; i++) {
    const c = s[i];
    if (quote === "'") {
      if (c === "'") quote = null;
    } else if (c === '\\') {
      i++;
    } else if (c === '"') {
      quote = quote === '"' ? null : '"';
    } else if (c === "'" && quote === null) {
      quote = "'";
    }
  }
  return quote !== null;
}

// A masked command with its redirects taken out, target and all, wherever
// they stand (`2> /dev/null git log`, `git 2>/dev/null log`), as the shell
// takes them out of the words it runs.
const plain = (s) => masked(s).replace(/_?\d*(<<?|>>?)_?\s*[^\s;&|()<>]*/g, ' ');

// A command with its quoted heredocs' bodies taken out, the data they are,
// which the shell neither runs, expands nor reads quotes in: the lines after
// a line with `<<'WORD'` (or `<<"WORD"`, `<<-`) outside quotes, through the
// line that is the word. An unquoted heredoc's body stays: the shell runs
// its substitutions (`$(git push origin main)`).
function withoutHeredocs(s) {
  const out = [];
  const waiting = [];
  for (const line of String(s).split('\n')) {
    if (waiting.length > 0) {
      const [word, tabs] = waiting[0];
      if ((tabs ? line.replace(/^\t+/, '') : line) === word) waiting.shift();
      continue;
    }
    out.push(line);
    // Outside the line's comment, which the shell doesn't read for one.
    const code = uncommented(line);
    for (const m of code.matchAll(/(?<!<)<<(?!<)(-?)\s*(['"])([A-Za-z0-9_]+)\2/g)) {
      if (!quotedAt(code, m.index)) waiting.push([m[3], m[1] === '-']);
    }
  }
  // A heredoc whose word never comes isn't one to trust: the command as given.
  return waiting.length > 0 ? String(s) : out.join('\n');
}

// A command with its comments taken out: a `#` outside quotes that starts a
// word, to the end of its line, which the shell never runs or reads quotes
// in.
function uncommented(s) {
  let out = '';
  let quote = null;
  // Whether the next character starts a word: after unquoted, unescaped
  // space or an operator.
  let start = true;
  const chars = [...String(s)];
  for (let i = 0; i < chars.length; i++) {
    const c = chars[i];
    if (quote === null && c === '#' && start) {
      while (i + 1 < chars.length && chars[i + 1] !== '\n') i++;
      continue;
    }
    out += c;
    if (quote === "'") {
      if (c === "'") quote = null;
    } else if (c === '\\' && i + 1 < chars.length) {
      // A backslash and a line break go, leaving the word where it was.
      if (chars[i + 1] !== '\n') start = false;
      out += chars[++i];
    } else if (c === '"') {
      quote = quote === '"' ? null : '"';
      start = false;
    } else if (c === "'" && quote === null) {
      quote = "'";
      start = false;
    } else if (quote === null) {
      start = /[\s;&|()]/.test(c);
    }
  }
  return out;
}

// What a repository's way to land forbids: `gh pr merge` where the way
// doesn't merge PRs through GitHub, and a push to the default branch, which
// every way (`switchboard landing`'s `lands`, src/repos.rs's `Way`) lands
// on through a PR. A PR stacked on another branch is merged by GitHub's auto-merge
// whatever the way but a merge service, as queue-and-clean's "GitHub's
// auto-merge" says, which turns it on with `--auto --match-head-commit`:
// that form is let through but under a merge service, the PR's base never
// asked of GitHub, which only `src/integrations` reaches, counted, so an
// immediate merge, or one without the head it checked, is what's refused.
// A repository with no way set,
// or a push whose branch can't be read from its words (`git push origin
// "$b"`), is left to Claude Code: this keeps a Claude from landing
// another way by mistake, and reads the directory a `-C` names, else the
// session's, never one a `cd` before it moves to.
const MERGES = new Set(['auto-merge', 'github-queue']);
const WAYS = {
  'switchboard-queue': "Switchboard's merge queue",
  'github-queue': "GitHub's merge queue",
  'auto-merge': "GitHub's auto-merge",
  service: 'A merge service',
};

// Options of git's and of `git push`'s and `gh pr merge`'s that take the
// next word as their value.
const GIT_VALUES = new Set(['-C', '-c', '--git-dir', '--work-tree', '--namespace', '--exec-path', '--config-env']);
const PUSH_VALUES = new Set(['--repo', '-o', '--push-option', '--receive-pack', '--exec']);
const PUSH_ALL = new Set(['--all', '--mirror', '--branches']);
const MERGE_VALUES = new Set([
  '-R', '--repo', '-b', '--body', '-F', '--body-file', '-t', '--subject', '--match-head-commit',
  '-A', '--author-email',
]);

// Each `git push` and `gh pr merge` a command runs, as what has to be looked
// up to judge it: a push's directory (`-C`), its remote (null for a bare
// push) and the branches it pushes to (null for a push with no refspec,
// which goes where `@{push}` says; none for `--tags` alone; `*` for every
// branch; `HEAD` for the current one), a merge's arguments, null for one
// that names another repository (`-R`, `GH_REPO`, a PR's URL), whose way this
// repository's doesn't say. Read from each command of the line with its
// quotes taken out and its redirects dropped.
export function landingCalls(command) {
  const text = uncommented(withoutHeredocs(String(command)));
  const found = [];
  for (const [from, to] of commands(text)) {
    const w = plain(text.slice(from, to)).trim().split(/\s+/).filter(Boolean);
    let i = 0;
    let otherRepo = false;
    while (i < w.length && (/^\w+=/.test(w[i]) || BEFORE.has(last(w[i])))) {
      if (w[i].startsWith('GH_REPO=')) otherRepo = true;
      i++;
    }
    const program = last(w[i] ?? '');
    if (program === 'git') {
      let dir = null;
      i++;
      while (i < w.length && w[i].startsWith('-')) {
        if (w[i] === '-C') dir = w[i + 1] ?? null;
        i += GIT_VALUES.has(w[i]) ? 2 : 1;
      }
      if (w[i] !== 'push') continue;
      const positional = [];
      let all = false;
      let tags = false;
      for (i++; i < w.length; i++) {
        if (w[i] === '--') {
          positional.push(...w.slice(i + 1));
          break;
        }
        if (PUSH_ALL.has(w[i])) all = true;
        else if (w[i] === '--tags') tags = true;
        else if (PUSH_VALUES.has(w[i])) i++;
        else if (!w[i].startsWith('-')) positional.push(w[i]);
      }
      const branches = positional.slice(1).map((r) => {
        const spec = r.replace(/^\+/, '');
        const dest = spec.includes(':') ? spec.slice(spec.indexOf(':') + 1) : spec;
        return dest.replace(/^refs\/heads\//, '');
      });
      const to = all ? ['*'] : branches.length > 0 || tags ? branches : null;
      found.push({ kind: 'push', dir, remote: positional[0] ?? null, to });
    } else if (program === 'gh' && w[i + 1] === 'pr' && w[i + 2] === 'merge') {
      const args = [];
      for (let k = i + 3; k < w.length; k++) {
        if (MERGE_VALUES.has(w[k])) {
          if (w[k] === '-R' || w[k] === '--repo') otherRepo = true;
          k++;
        } else if (/^(--repo=|-R.)/.test(w[k]) || (!w[k].startsWith('-') && w[k].includes('://'))) {
          // A PR's URL may name any repository.
          otherRepo = true;
        } else if (!w[k].startsWith('-')) {
          args.push(w[k]);
        }
      }
      // `--disable-auto` stops a merge rather than making one.
      if (!w.includes('--disable-auto')) {
        const auto = w.includes('--auto') && w.some((x) => x === '--match-head-commit');
        found.push({ kind: 'merge', args: otherRepo ? null : args, auto });
      }
    }
  }
  return found;
}

// Why the repository's way refuses a command, or null. `look` answers what
// the command's words can't: `landing(dir)` (`switchboard landing --json`,
// null when it fails, as it does with no way set), `branch(dir, ref)` (the
// branch `HEAD` names, or the `<remote>/<branch>` `@{push}` does, null when
// none). A push counts only to origin, whose default branch `landing`
// names, never to another remote, a fork's `main` among them.
export async function landingRefused(command, look) {
  for (const call of landingCalls(command)) {
    if (call.kind === 'merge' && call.args === null) continue;
    const landing = await look.landing(call.kind === 'push' ? call.dir : null);
    const way = landing?.lands;
    const main = landing?.defaultBranch;
    if (!way || !main) continue;
    const name = `${landing.repo ?? 'This repository'} lands by ${WAYS[way] ?? way} (\`${way}\`)`;
    const change = "land it as /queue-and-clean does, or choose another way on the repository's row in Settings' Repositories";
    if (call.kind === 'push') {
      let { remote, to } = call;
      if (to === null) {
        const push = (await look.branch(call.dir, '@{push}')) ?? '';
        remote ??= push.slice(0, push.indexOf('/'));
        to = [push.slice(push.indexOf('/') + 1)];
      }
      // `--all` or `--tags` with no remote goes to the default one.
      remote ??= 'origin';
      if (remote !== 'origin') continue;
      to = await Promise.all(to.map((t) => (t === 'HEAD' ? look.branch(call.dir, 'HEAD') : t)));
      if (to.some((t) => t === '*' || t === main)) {
        return `Switchboard's permissions in its panes deny this: ${name}, not a push to its default branch, ${main}: ${change}`;
      }
    } else if (call.kind === 'merge' && !MERGES.has(way)) {
      if (way === 'service' || !call.auto) {
        return `Switchboard's permissions in its panes deny this: ${name}, not \`gh pr merge\`: ${change}`;
      }
    }
  }
  return null;
}

// The lookups `landingRefused` asks for, on the host, each only for a
// command that pushes or merges.
function lookOn($) {
  const run = async (argv, cwd) => {
    try {
      const init = cwd ? { cwd, timeoutMs: 15000 } : { timeoutMs: 15000 };
      const { exitCode, stdout } = await $.process.run(argv, init);
      return exitCode === 0 ? stdout.trim() : null;
    } catch {
      return null;
    }
  };
  return {
    landing: async (dir) => {
      const out = await run(['switchboard', 'landing', '--json'], dir);
      try {
        return out ? JSON.parse(out) : null;
      } catch {
        return null;
      }
    },
    branch: async (dir, ref) => {
      const out = await run(['git', 'rev-parse', '--abbrev-ref', ref], dir);
      if (!out || out === 'HEAD') return null;
      return out;
    },
  };
}

// Claude Code's verdict for a call no rule, hook, check or limit decided.
function plainAsk(v) {
  return v?.decision === 'ask' && !v.rule && !v.hook && !v.setting && !v.plugin && !v.ceiling;
}

// Settings' pane_permissions, as Switchboard reads it, asked once a load:
// off leaves every call to Claude Code.
let wanted;
async function askWanted($) {
  try {
    const { exitCode, stdout } = await $.process.run(['switchboard', 'setting', SETTING], {
      timeoutMs: 5000,
    });
    return !(exitCode === 0 && stdout.trim() === 'off');
  } catch {
    return true;
  }
}
function on($) {
  wanted ??= askWanted($);
  return wanted;
}

export function register(hook) {
  hook('tool.check', { tool: 'Bash' }, async ($, e, next) => {
    if (!(await on($))) return next(e);
    const way = await landingRefused(String(e.input?.command ?? ''), lookOn($));
    if (way) return { decision: 'deny', reason: way };
    const verdict = await next(e);
    if (plainAsk(verdict) && allows(e.input?.command ?? '')) {
      return { decision: 'allow', reason: "One of Switchboard's own commands, which its instructions run" };
    }
    return verdict;
  });
}
