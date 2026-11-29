// Switchboard's tool-call hooks, written by `switchboard setup`
// (src/setup/plugin.rs, from src/setup/agent.js). PreToolUse,
// PostToolUse and PostToolUseFailure run on every tool call, and a command
// hook starts a process each time, which a security agent that inspects
// every process made slow. So this sends them from Claude Code's own
// process to the server's socket, over HTTP (src/agent/http.rs), with the
// JSON `switchboard hook` would read and the pane it would name, waiting
// at most two seconds: the second `switchboard hook` waited on the server,
// and the moment it took to read the sessions' files first, which the
// server now reads and saying nothing when the server doesn't answer. A
// server too old to answer gets `switchboard hook` run as before.
//
// PreToolUse rides `tool.call` here, without the hook's own fields, so they
// are put back from the call and the session. The server's answer to it
// (hands-free's deny of a question box, the landing push's ask) is
// Claude Code's verdict: a deny refuses the call, and an ask is given as
// the call's `tool.check` verdict, which comes after.

const WAIT_MS = 2000;

// The matchers assets/claude-settings.json gives each event's
// `switchboard hook`, put in by src/setup/plugin.rs as it writes this file,
// so a tool the asset doesn't hook isn't sent.
const MATCHERS = {};

// Whether one of the event's matchers takes the tool, as Claude Code reads
// a matcher: empty or `*` any tool, else the tool's whole name against it
// as a regular expression (which a plain name or `Edit|Write` is too).
function hooked(event, tool) {
  return (MATCHERS[event] ?? []).some((m) => {
    if (m === '' || m === '*') return true;
    try {
      return new RegExp(`^(?:${m})$`).test(tool ?? '');
    } catch {
      return m === tool;
    }
  });
}

// The asks the server answered, by the call they are for, until its check.
const asks = new Map();

// The call an ask is kept under: its id, else its tool and input, so an
// ask is never dropped for a call that comes without one.
function callKey(e) {
  if (e.tool_use_id) return `id:${e.tool_use_id}`;
  return `call:${e.tool}:${JSON.stringify(toolInput(e))}`;
}

async function env($) {
  const [named, state, home, pane, helper] = await Promise.all([
    $.env.get('SWITCHBOARD'),
    $.env.get('SWITCHBOARD_STATE_DIR'),
    $.env.get('HOME'),
    $.env.get('SWITCHBOARD_PANE'),
    $.env.get('SLACK_RELAY_HELPER'),
  ]);
  // The socket `switchboard hook` would reach (src/mux/socket.rs's
  // socket_path): a pane's, else the state directory's.
  const dir = state || (home ? `${home}/.local/state/switchboard` : '');
  const socket = named || (dir ? `${dir}/sock` : '');
  return { socket, pane, quiet: !!helper };
}

// The server's answer, a JSON object for Claude Code to read, or undefined.
async function send($, event, payload) {
  const { socket, pane, quiet } = await env($);
  // The relay's own Haiku sessions inherit these hooks; their turns are
  // Slack calls, not work anyone is waiting on.
  if (quiet) return undefined;
  const body = JSON.stringify(payload);
  if (socket) {
    const headers = { 'content-type': 'application/json' };
    if (pane) headers['x-switchboard-pane'] = pane;
    try {
      const answer = await Promise.race([
        $.http.fetch(`http://switchboard/hook/${event}`, {
          method: 'POST',
          headers,
          body,
          socketPath: socket,
        }),
        $.clock.sleep(WAIT_MS).then(() => 'late'),
      ]);
      if (answer === 'late') return undefined;
      if (answer.ok) return parse(answer.text);
      if (answer.status !== 404) return undefined;
    } catch {
      // No server, or one that doesn't speak HTTP: the command below.
    }
  }
  try {
    const { stdout } = await $.process.run(['switchboard', 'hook', event], {
      stdin: body,
      timeoutMs: 5000,
    });
    return parse(stdout);
  } catch {
    return undefined;
  }
}

function parse(text) {
  try {
    const value = JSON.parse(text.trim());
    return value && typeof value === 'object' && !Array.isArray(value) ? value : undefined;
  } catch {
    return undefined;
  }
}

// The tool's input as `tool.check` has it (`e.input`, as
// src/setup/permissions.js reads it), else the call's own fields.
function toolInput(e) {
  const { tool, tool_use_id, agentId, requestMeta, consent, input, ...rest } = e;
  return input && typeof input === 'object' ? input : rest;
}

// PreToolUse's JSON, as Claude Code gives a command hook.
async function preToolUse($, e) {
  const { tool, tool_use_id, agentId } = e;
  const input = toolInput(e);
  const [session_id, cwd, info] = await Promise.all([
    $.session.id(),
    $.session.cwd(),
    $.session.info().catch(() => ({})),
  ]);
  const payload = {
    session_id,
    transcript_path: info?.transcriptPath,
    cwd,
    hook_event_name: 'PreToolUse',
    tool_name: tool,
    tool_input: input,
  };
  if (tool_use_id) payload.tool_use_id = tool_use_id;
  if (agentId) payload.agent_id = agentId;
  return payload;
}

export function register(on) {
  on('tool.call', async ($, e, next) => {
    if (!hooked('PreToolUse', e.tool)) return next(e);
    // A hook that fails never stops the call, as `switchboard hook` exits 0.
    let out;
    try {
      out = (await send($, 'PreToolUse', await preToolUse($, e)))?.hookSpecificOutput;
    } catch {
      out = undefined;
    }
    const reason = out?.permissionDecisionReason ?? '';
    if (out?.permissionDecision === 'deny') return { deny: reason };
    const key = callKey(e);
    if (out?.permissionDecision === 'ask') asks.set(key, reason);
    try {
      return await next(e);
    } finally {
      asks.delete(key);
    }
  });
  on('tool.check', async ($, e, next) => {
    const verdict = await next(e);
    const key = callKey(e);
    if (!asks.has(key) || verdict?.decision === 'deny') return verdict;
    // Marked as a hook's, as the command hook's ask was, so it is never the
    // plain ask auto mode's classifier rules on (`plainAsk` in
    // src/setup/permissions.js) and the user is asked whatever an allow
    // rule says.
    return { decision: 'ask', reason: asks.get(key), hook: 'switchboard:PreToolUse' };
  });
  on('classic.PostToolUse', async ($, e, next) => {
    if (hooked('PostToolUse', e.tool_name)) await send($, 'PostToolUse', e);
    return next(e);
  });
  on('classic.PostToolUseFailure', async ($, e, next) => {
    if (hooked('PostToolUseFailure', e.tool_name)) await send($, 'PostToolUseFailure', e);
    return next(e);
  });
}
