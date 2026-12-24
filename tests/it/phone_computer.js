// The computer as the phone app (assets/phone/app.js) hears it, for the
// app's tests in Node (phone.rs), after a page that made `ctx`: the event
// stream it opens and what it says on it, in the core protocol
// (crates/protocol), from tabs and views written short.
let source = null; // the event stream open now
const computer = {
  said: [], // each thing the app ran, answered or asked for, in words
  ran: () => computer.said.filter((said) => !said.startsWith("ask ")),
  follows: [], // the conversations it follows, each time that changes
  // What it is told: an answer to a message, or nothing for none.
  answer: (message) => (message.type === "ask" ? { type: "offers", offers: [] } : done("")),
  // How the relay takes a message, by its status; a promise for one stalled.
  takes: () => 200,
  opened: [], // what each stream said it follows and holds, as it opened
  route: () => new Promise(() => {}), // the other routes
};
const done = (say, more) => ({ type: "done", say, copy: null, go: null, open: null, ...more });
const refuse = (why) => ({ type: "refused", why });
const inWords = (m) => {
  const on = Object.values(m.on || {}).join(" ");
  if (m.type === "run") return [m.action, on, JSON.stringify(m.given)].join(" ");
  if (m.type === "answer") return "answer to " + m.question + " " + m.answer.value;
  const { type, ...wanted } = m.wanted;
  return "ask " + type + " " + JSON.stringify(type === "offers" ? wanted.on : wanted);
};
const heard = (data) => source.onmessage({ data: JSON.stringify(data) });
const answered = (body, status = 200) => Promise.resolve({ ok: status === 200, status, json: async () => body });
ctx.EventSource = class {
  constructor(path) {
    source = this;
    computer.opened.push(JSON.parse(Buffer.from(path.split("hello=")[1], "base64url").toString()));
  }
  close() {}
};
ctx.fetch = (path, opts) => {
  if (path !== "/api/say") return computer.route(path, opts);
  const { message } = JSON.parse(opts.body);
  const status = computer.takes(message);
  if (status !== 200) return typeof status === "number" ? answered({ error: "down" }, status) : status;
  if (message.type === "follow") {
    computer.follows.push(message.parts.filter((p) => p.type === "conversation").map((p) => p.pane).join(","));
    return answered({});
  }
  computer.said.push(inWords(message));
  const told = computer.answer(message);
  const { request } = message;
  if (told) queueMicrotask(() => heard({ messages: [message.type === "ask" ? { type: "reply", request, reply: told } : { type: "outcome", request, outcome: told }] }));
  return answered({});
};
Object.assign(ctx, { btoa, atob, TextEncoder });

const GROUP_OF = { waiting: "needs", done: "needs", working: "working", background: "monitoring", idle: "idle" };
const NAME_OF = { needs: "Needs you", working: "Working", monitoring: "Monitoring", idle: "Idle" };
const paneOf = (t) => Number(t.pane.slice(1));
const wireTab = (t, place) => ({
  id: paneOf(t),
  number: t.index,
  name: t.name || "",
  repository: t.repo || "",
  group: t.stage || GROUP_OF[t.state],
  place,
  claude: t.state,
  since: null,
  badge: t.badge || t.state,
  waits_on: t.wait || null,
  doing: t.doing ? { tool: t.doing.tool, argument: t.doing.arg, since: 1 } : null,
  says: t.words || "",
  last_turn: t.turn || null,
  flagged: !!t.pinned,
  reminder: t.remind ? { ...t.remind, at: t.remind.at * 1000 } : null,
  branch: t.branch || null,
  pr: t.pr || null,
  ticket: t.ticket || null,
  note: t.note || null,
  panes: [paneOf(t)],
});
const wirePane = (t) => ({ id: paneOf(t), tab: paneOf(t), prompt: t.prompt ? t.prompt.id : null, can_stop: !!t.stoppable, asks_unread: !!t.unread });
const wirePrompt = (t) => ({
  id: t.prompt.id,
  pane: paneOf(t),
  question: t.prompt.question || "",
  options: t.prompt.options.map((o) => ({ number: o.n, words: o.label, detail: "", ticked: null })),
  on: null,
  several: false,
  words: t.prompt.free || null,
  steps: [],
  showing: null,
  answers: [],
});
const wireOffer = (o) => ({
  action: o.action,
  words: o.label,
  allowed: true,
  why_not: "",
  asks: !!o.asks,
  choices: Object.fromEntries(Object.entries(o.given || {}).map(([need, value]) => [need, [{ value, words: value, detail: "", group: "" }]])),
});
const wireView = (v) => ({
  id: v.key,
  title: v.title,
  line: v.line,
  needs_you: v.needs || 0,
  state: v.state || "idle",
  groups: (v.groups || []).map((g) => ({
    title: g.title,
    items: g.items.map((i) => ({ time: null, ...i, offers: (i.offers || []).map(wireOffer) })),
  })),
  offers: (v.offers || []).map(wireOffer),
  standing: { type: "loaded" },
  holds: v.holds || null,
});
const TABS_ACTIONS = ["answer", "step", "message", "stop", "mark-seen", "remind", "clear-reminder", "flag", "unflag", "close-tab", "new-claude"];
const VIEWS_ACTIONS = ["read-again", "pause-autopilot", "resume-autopilot"];

// What the stream brings of `tabs`: the parts whole, as it opens. `more`
// may hold `views` (none is phone_views off), `without` (the actions the
// computer's settings take away), `tickets`, `notes`, and the relay's own
// `build` and `screen`.
let changes = 0;
function wire(tabs, more = {}) {
  const { views, without = [], tickets = [], notes = [], ...relays } = more;
  const groups = [...new Set(tabs.map((t) => t.stage || GROUP_OF[t.state]))].map((key) => ({ key, name: (tabs.find((t) => t.stage === key) || {}).group || NAME_OF[key] || key }));
  const actions = [...TABS_ACTIONS, ...(views ? VIEWS_ACTIONS : [])].filter((name) => !without.includes(name));
  const parts = [
    { type: "tabs", groups, tabs: tabs.map(wireTab) },
    { type: "panes", panes: tabs.map(wirePane) },
    { type: "prompts", prompts: tabs.filter((t) => t.prompt).map(wirePrompt) },
    { type: "prs", prs: [] },
    { type: "tickets", tickets },
    { type: "notes", notes },
    { type: "views", views: (views || []).map(wireView) },
    { type: "actions", actions: actions.map((name) => ({ name })) },
  ];
  const welcome = { type: "welcome", run: "run", parts: [], views: (views || []).map((v) => v.key), actions };
  return { stream: "stream", ...relays, messages: [welcome, { type: "state", change: ++changes, parts }] };
}
const tell = (tabs, more) => heard(wire(tabs, more));

// A pane's conversation whole, each message where it is in the transcript.
function talk(pane, messages, more = {}) {
  const conversation = {
    pane,
    id: "talk",
    from: 0,
    earlier: false,
    ...more,
    messages: messages.map(wireSaid),
  };
  heard({ messages: [{ type: "state", change: ++changes, parts: [{ type: "conversation", conversation }] }] });
}
const wireSaid = (m, i) => ({
  place: m.offset === undefined ? i : m.offset,
  who: { type: m.who === "look" ? "showed" : m.who },
  text: m.text,
  pictures: [],
  at: m.at,
  queued: false,
});
