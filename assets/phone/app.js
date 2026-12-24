// The phone app (src/phone), boards 164 to 169 and 173 to 176: the drawer of Claude
// tabs, Needs you first, with its search; a tab's channel of recent turns
// with the prompt it waits on as a card of buttons; the composer; pairing.
// Everything shown comes from the computer's own answers and is put on the
// page as text, never as HTML: Claude's replies are Markdown, parsed by the
// vendored markdown-it (raw HTML off) and built into elements from its
// tokens (`markdown`), so nothing in a reply is read as HTML. Images from the photo library (board 174)
// wait over the composer and go with the message, kept on the computer first.
"use strict";

// The commit of the build serving the page, put in as it is served
// (src/phone/build.rs).
const BUILD = "dev";

const app = document.getElementById("app");
const state = {
  me: null,
  tabs: [],
  live: false,
  lastHeard: 0,
  unreached: false, // the computer couldn't be reached as the app opened
  reconnectingUntil: 0, // while the stream is opened again after the page slept, "Reconnecting" rather than "offline"
  open: null, // the pane's number of the tab open, or null for the drawer
  messages: [],
  answered: null, // what was answered last, for the folded card
  search: "", // what is typed in the drawer's search, kept while a tab is open
  turnsLoaded: false, // the open tab's turns were read, so a message drawn since arrived while it was open
  from: 0, // the place in its conversation the open tab's earliest turns loaded start at, which the next earlier ones end at
  earlier: false, // whether the open tab's conversation has turns before those loaded
  conversation: "", // which conversation the open tab's turns are of, a new one in its pane having none of the last's
  loadingEarlier: false, // the turns before the earliest shown are being read
  sent: null, // { pane, key }: the prompt (and its ticks) an answer was sent for, whose buttons wait
  chosen: [], // { file, url }: the images chosen from the photo library, waiting over the composer
  full: null, // the name of the image shown whole, or null
  whole: false, // the open tab's name shown whole at the top, until another tab or the drawer shows
  error: "",
  explained: "", // promptKey's id and the option's number whose explainer shows, kept across redraws
  turnKeys: [], // the keys of the open tab's turns last drawn, oldest first (`turns`)
  unfolded: new Set(), // the open tab's messages opened with Show all (`messageKey`), and turns' steps opened (`turns`), kept across redraws
  tabsOpened: 0, // how many times a tab's channel was opened, so Start's answer knows whether you went elsewhere meanwhile
  opening: null, // { tab, until }: a tab opened from the phone, by its id, its channel opened once the stream lists it, given up at `until`
  menu: null, // { pane, asking, sheet, remind }: the tab whose menu or sheet shows, whether Close tab's question or the reminder's sheet does, and the tab's sheet when it does
  reminders: true, // whether Remind me is offered (Settings' reminders)
  screen: true, // whether Show the screen is offered (Settings' phone_screen), from the stream
  remindTimes: [], // { label, clock }: the reminder box's times, with the clock time each meant when last asked
  views: null, // mission control's views for the panel, from the stream; null while Settings' phone_views is off
  panel: null, // { view, shown }: the panel showing, on a view's items (its key, `tab:<kind>` for the tab's own) or the list (null), and the tab's view shown last
  tabView: null, // { key, data, error }: the tab's view read for the panel, its key the pane's number and its kind
  refreshed: {}, // when PRs and CI were last asked again from the panel, by view
  tabViewOf: "", // the PR or ticket the tab's view is of as it was listed when last read, read again once it differs
  taken: null, // the open tab's conversation as it was last drawn from
};

function el(tag, attrs, ...kids) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") node.className = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else node.setAttribute(k, v === true ? "" : v);
  }
  for (const kid of kids.flat()) {
    if (kid === null || kid === undefined || kid === false) continue;
    node.append(kid instanceof Node ? kid : document.createTextNode(String(kid)));
  }
  return node;
}

// A short tap of feedback: `navigator.vibrate`
// where the browser has it, as Android's does; else a click on the label of a
// switch made for it and removed at once, which iOS 18 and later answer with a
// haptic tick, as the ios-haptics library does. Safari exposes no `switch`
// property to test for, and the click is harmless where nothing answers it.
function buzz() {
  if (typeof navigator.vibrate === "function") {
    navigator.vibrate(10);
    return;
  }
  const input = el("input", { type: "checkbox", switch: true, tabindex: "-1", "aria-hidden": "true" });
  const label = el("label", { "aria-hidden": "true" }, input);
  label.style.display = "none"; // through the CSSOM: the CSP refuses an inline style attribute
  document.body.append(label);
  label.click();
  label.remove();
}

// The controlling service worker's build: "none" while no worker controls
// the page, "unknown" for one too old to answer, null until it answers.
let workerBuild = null;

// Each request says which builds the page and its worker are, so the
// computer's log says when a phone runs one from before a restart.
function buildHeader() {
  return { "X-Switchboard-Build": "page=" + BUILD + (workerBuild ? " worker=" + workerBuild : "") };
}

async function askWorkerBuild() {
  const worker = navigator.serviceWorker && navigator.serviceWorker.controller;
  const answer = worker ? await askWorker(worker, { build: true }).catch(() => ({})) : {};
  // A worker that was replaced while it was asked answers for nothing: the
  // ask the change started says what controls the page now.
  if (worker !== (navigator.serviceWorker && navigator.serviceWorker.controller)) return;
  workerBuild = worker ? String(answer.build || "unknown") : "none";
  redrawBuildLine();
  catchUp();
}

// The server's build read again, for a page left open while Switchboard
// restarted on a new one: as it comes back and as a new worker takes over.
async function readServerBuild() {
  const me = await api("/api/me").catch(() => null);
  if (me && me.build) serverBuildIs(me.build);
}

// The server's build as `/api/me` or the stream names it.
function serverBuildIs(build) {
  if (!state.me) return;
  state.me.build = build;
  redrawBuildLine();
  catchUp();
}

// ── Updating itself to the computer's build ──
// A home-screen app on iOS stays alive in the background for days, so the
// page takes up a new build by itself rather than waiting to be reopened:
// finding the server's build differs (as it comes back, or from the
// stream), it asks the browser for the new worker, which takes over as it
// installs (sw.js), and then reloads on the tab it had open, its panel or
// view closed. With no worker controlling the page, or its worker already
// the server's build, it reloads without one. The reload waits while something would be lost (`busy`). The build
// it reloaded for is kept for the page's session, so a reload that brought
// the old page back says the app is behind rather than reloading again.
const RELOADED = "switchboard-reloaded-for";
const UPDATE_MS = 30000; // how long a new worker has to take over
let updatingTo = null; // the server's build an update is under way to
let failedFor = null; // the server's build an update to failed
let reloadFailedFor = null; // the build a reload brought the old page back for, which coming back never tries again
let reloadWanted = false;
let updateTimer = null;

// The build the page reloaded for, kept for its session; `set` keeps
// another, null forgets it.
function reloadedFor(set) {
  try {
    if (set === null) sessionStorage.removeItem(RELOADED);
    else if (set) sessionStorage.setItem(RELOADED, set);
    return sessionStorage.getItem(RELOADED);
  } catch (_) {
    return null;
  }
}

const serverBuild = () => (state.me && state.me.build) || null;
const pageBehind = () => !!serverBuild() && BUILD !== serverBuild();
const workerBehind = () => !!workerBuild && workerBuild !== "none" && workerBuild !== (serverBuild() || BUILD);

// As the page starts on the server's build: a reload that brought the same
// old page back failed, and one that took it up is forgotten.
function startedOn(server) {
  const reloaded = reloadedFor();
  if (!reloaded) return;
  reloadedFor(null);
  if (reloaded === server && BUILD !== server) failedFor = reloadFailedFor = server;
}

async function catchUp() {
  const server = serverBuild();
  if (!pageBehind() && !workerBehind()) {
    updatingTo = null;
    failedFor = null;
    return;
  }
  if (updatingTo === server || failedFor === server) return;
  const sw = typeof navigator !== "undefined" && navigator.serviceWorker;
  const controller = sw && sw.controller;
  // A worker that hasn't said its build yet: its answer comes back here.
  if (controller && workerBuild === null) return;
  updatingTo = server;
  redrawBuildLine();
  if (!controller || !workerBehind()) return reloadWhenFree();
  const failed = () => {
    if (updatingTo !== server) return;
    updatingTo = null;
    failedFor = server;
    redrawBuildLine();
  };
  try {
    const registration = await sw.getRegistration();
    if (!registration) return failed();
    await registration.update();
    const isNewWorker = !!(registration.installing || registration.waiting) || registration.active !== sw.controller;
    if (!isNewWorker) return failed();
  } catch (_) {
    return failed();
  }
  clearTimeout(updateTimer);
  updateTimer = setTimeout(failed, UPDATE_MS);
}

// A new worker took over: the page reloads when it is behind, even after
// the update was given up on, since a late takeover still brings the new
// build; a page that is the server's build only needed the worker.
function workerTookOver() {
  clearTimeout(updateTimer);
  failedFor = null;
  if (!pageBehind()) return;
  updatingTo = serverBuild();
  redrawBuildLine();
  reloadWhenFree();
}

// What a reload would lose: words or photos in the composer, a prompt with
// options ticked, a menu or question open, a request under way or just
// ended, a toast showing, a finger on the page, or a step back in the page's history under way
// (the panel's Go to tab, which opens the tab once it lands).
// Sends, answers and other requests that change something, under way: a
// reload would cut them off, so it waits for them, and for a moment after,
// so what one said as it ended (an error under the card) can be read, and is
// asked again then.
const SAID_MS = 3000;
let sending = 0;
async function whileSending(work) {
  sending++;
  try {
    return await work();
  } finally {
    setTimeout(() => {
      sending--;
      reloadIfFree();
    }, SAID_MS);
  }
}

// One line of presses a tab, for every view of it opened, so a view closed
// and opened again goes on after the presses still being sent; text that
// didn't land waits there, in the order typed, for the tab's field, and
// what was left in its field as the view closed (`draft`) after it.
const pressesOf = new Map();

function busy() {
  const field = app.querySelector(".composer textarea");
  const drafting = (!!field && field.value.trim() !== "") || state.chosen.length > 0;
  const tab = current();
  const prompt = tab && tab.prompt;
  const partlyAnswered = !!prompt && !!prompt.multi && prompt.options.some((o) => o.checked);
  // The screen view open, its keys and what is typed there going with a reload.
  // Text a tab's screen didn't take, waiting for its field: only while the
  // tab is listed and its screen can be opened, so a tab gone holds nothing.
  const textLost =
    state.screen !== false &&
    [...pressesOf].some(([n, p]) => (p.lost.length > 0 || p.draft) && state.tabs.some((t) => number(t) === n));
  return drafting || partlyAnswered || !!state.menu || !!screenShown || textLost || sending > 0 || toasts > 0 || !!unwinding || isTouched();
}

function reloadWhenFree() {
  reloadWanted = true;
  reloadIfFree();
}

// Asked as the page redraws, as the composer changes and as the app comes
// back, so the reload comes as soon as nothing holds it. The page's history
// step is put back to the tab alone, so it opens with no view over it: the
// tab it had open, or a tapped push's it hasn't opened yet, whose address
// (the one the service worker sent the page to) is never written over, and
// whose tap is carried through the reload for the page to open once it has
// read the tabs.
function reloadIfFree() {
  if (!reloadWanted || busy()) return;
  reloadWanted = false;
  reloadedFor(serverBuild());
  // The builds it ran told the computer first, so phone.log can say it
  // updated itself; kept alive, it goes as the page unloads.
  fetch("/api/me", { credentials: "same-origin", headers: buildHeader(), keepalive: true }).catch(() => {});
  const tap = addressTap() || (pendingTap && pendingTap.posted) || null;
  carryTap(tap);
  setAddress(tap ? tap.tab : state.open || "");
  location.reload();
}

// From the page's first moment, since a new worker can take over before the
// page has asked the computer anything.
if (typeof navigator !== "undefined" && navigator.serviceWorker) {
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    tellWorkerTook();
    workerTookOver();
    askWorkerBuild().catch(() => {});
    readServerBuild();
  });
}

function redrawBuildLine() {
  const line = app.querySelector(".build-line");
  if (line) line.replaceWith(buildLine());
}

// The dim line at the end of the drawer: the app's build, short; while the
// worker or the page isn't the server's build (the page's, from a server
// that names none), that it is updating to it, or, once the update failed,
// which is behind and how to take up the new one.
function buildLine() {
  const shorten = (build) => build.split("+").map((c) => c.slice(0, 7)).join("+");
  const behind = workerBehind() ? "worker" : pageBehind() ? "app" : null;
  const failed = !!behind && failedFor === (serverBuild() || BUILD);
  const text = !behind ? "build " + shorten(BUILD) : failed ? behind + " behind, close and reopen the app" : "Updating to " + shorten(serverBuild() || BUILD) + "…";
  return el("div", { class: "build-line" + (failed ? " behind" : "") }, text);
}

// A request of the computer; one that changes something holds a reload.
function api(path, body) {
  return body === undefined ? request(path) : whileSending(() => request(path, body));
}

// A request given up after `ms`, so one stalled on a network gone quiet
// fails rather than waiting for good. Given up, it may still have been done
// (its answer lost), which the error says (`unsure`).
async function requestWithin(path, body, ms) {
  const stop = typeof AbortController === "function" ? new AbortController() : null;
  const timer = setTimeout(() => stop && stop.abort(), ms);
  const givenUp = () => Object.assign(new Error("the computer didn't answer"), { unsure: true });
  try {
    const data = await request(path, body, stop && stop.signal);
    // Given up partway through its answer, which then reads as none.
    if (stop && stop.signal.aborted) throw givenUp();
    return data;
  } catch (e) {
    if (stop && stop.signal.aborted) throw givenUp();
    // No answer at all (the connection dropped: fetch's TypeError), or the
    // phone app's process losing the server once it had the ask (503): it
    // may have been done all the same.
    if (e instanceof TypeError || e.status === 503) e.unsure = true;
    throw e;
  } finally {
    clearTimeout(timer);
  }
}

async function request(path, body, signal) {
  const res = await fetch(path, {
    signal,
    method: body === undefined ? "GET" : "POST",
    headers: { ...(body === undefined ? {} : { "Content-Type": "application/json" }), ...buildHeader() },
    body: body === undefined ? undefined : JSON.stringify(body),
    credentials: "same-origin",
  });
  let data = null;
  try {
    data = await res.json();
  } catch (_) {
    data = null;
  }
  if (res.status === 403) {
    await start();
    throw new Error("refused");
  }
  if (!res.ok) throw Object.assign(new Error((data && data.error) || res.statusText), { status: res.status });
  return data;
}

const number = (tab) => String(tab.pane || "").replace(/^%/, "");

// ── What the computer sends (crates/protocol) ──
// The app speaks the core protocol as a phone: the parts it follows come
// whole and then as what changes in them, folded into `holding` as they
// arrive; what it draws from them (`state`) is made of them only as they
// are drawn (`takeStreamed`). The computer says what a state is by name, and
// the marks and tones for each are the app's own, the sidebar's and mission
// control's.

// What is followed whatever shows; the conversations of the tabs shown beside.
const FOLLOWED = ["tabs", "panes", "prompts", "prs", "tickets", "notes", "views", "actions"];

const holdingNothing = () => ({
  run: null, // the server's run its changes are numbered in
  change: 0, // the newest change held
  views: [], // the views' ids, in mission control's order
  parts: {}, // each part's things by the part's name, once sent
  groups: [], // the tabs' groups
  conversations: {}, // by pane
});
let holding = holdingNothing();

const partKey = (part) => (part.type === "conversation" ? "conversation:" + part.pane : part.type);

// The parts held whole, for a stream opened again to be sent only what it missed.
const partsHeld = () => [
  ...FOLLOWED.filter((name) => holding.parts[name]).map((type) => ({ type })),
  ...Object.keys(holding.conversations).map((pane) => ({ type: "conversation", pane: Number(pane) })),
];

function holdWhole(part) {
  if (part.type === "conversation") holding.conversations[part.conversation.pane] = part.conversation;
  else if (FOLLOWED.includes(part.type)) holding.parts[part.type] = part[part.type];
  if (part.type === "tabs") holding.groups = part.groups;
}

// A thing in the place of the one with its id, or after the rest.
function putIn(name, thing) {
  const all = holding.parts[name] || [];
  const at = all.findIndex((t) => t.id === thing.id);
  holding.parts[name] = at < 0 ? [...all, thing] : all.map((t, i) => (i === at ? thing : t));
}

const THINGS = { tab: "tabs", pane: "panes", prompt: "prompts", pr: "prs", ticket: "tickets", note: "notes", view: "views" };

function holdChange(to) {
  if (to.type === "whole") return holdWhole(to.part);
  if (to.type === "groups") holding.groups = to.groups;
  else if (to.type === "actions") holding.parts.actions = to.actions;
  else if (to.type === "said") {
    const c = holding.conversations[to.pane];
    if (!c) return;
    // One sent again (a stream opened again after it was taken) is there already.
    const last = c.messages.length ? c.messages[c.messages.length - 1].place : -1;
    holding.conversations[to.pane] = { ...c, messages: c.messages.concat(to.messages.filter((m) => m.place > last)) };
  } else if (THINGS[to.type]) putIn(THINGS[to.type], to[to.type]);
  else {
    const gone = to.type.replace(/_gone$/, "");
    const name = THINGS[gone];
    if (name && holding.parts[name]) holding.parts[name] = holding.parts[name].filter((t) => t.id !== to[gone]);
  }
}

// ── A tab, from its states ──

// Each badge's mark and tone, and whether it turns, as the sidebar draws it (`Mark::of_badge`).
const BADGES = {
  waiting: ["●", "needs"],
  done: ["✓", "passed"],
  working: ["⠋", "working", true],
  background: ["⠋", "working", true],
  review: ["◐", "working", true],
  ci: ["⠋", "working", true],
  queue: ["△", "landing", true],
  deploy: ["⠋", "working", true],
  scheduled: ["⠋", "working", true],
  monitor: ["⠋", "working", true],
  idle: ["○", "idle"],
  queued: ["▲", "landing"],
  merged: ["✓", "passed"],
  landing: ["▲", "landing"],
  failing: ["✕", "failed"],
  flagged: ["⚑", "needs"],
  later: ["◷", "idle"],
  reminder: ["◷", "needs"],
  slot: ["◌", "working"],
};

// Each group's tone, its heading's in the sidebar.
const TONE_OF_STAGE = {
  needs: "needs",
  waiting: "landing",
  flagged: "needs",
  failing: "failed",
  working: "working",
  monitoring: "working",
  review: "working",
  ci: "working",
  queue: "landing",
  scheduled: "working",
  queued: "landing",
  landing: "landing",
  deploy: "working",
  merged: "passed",
  later: "idle",
  "reminders-elsewhere": "needs",
};

function promptFrom(p) {
  return {
    id: p.id,
    question: p.question,
    options: p.options.map((o) => ({ n: o.number, label: o.words, detail: o.detail, checked: o.ticked })),
    multi: p.several,
    free: p.words,
    cursor: !p.on ? null : p.on.type === "option" ? p.on.number : "submit",
    steps: p.steps.map((s) => ({ name: s.name, answered: s.answered, submit: s.submits })),
    shown: p.showing,
    review: p.answers,
  };
}

function tabFrom(t, now) {
  const pane = now.panes.find((p) => p.tab === t.id);
  if (!pane) return null;
  const [mark, tone, spins] = BADGES[t.badge] || BADGES.idle;
  const group = holding.groups.find((g) => g.key === t.group);
  const prompt = now.prompts.find((p) => p.id === pane.prompt);
  return {
    id: t.id,
    pane: "%" + pane.id,
    index: t.number,
    name: t.name,
    repo: t.repository,
    branch: t.branch,
    state: t.claude,
    wait: t.waits_on,
    doing: t.doing && { tool: t.doing.tool, arg: t.doing.argument },
    turn: t.last_turn,
    prompt: prompt ? promptFrom(prompt) : null,
    stoppable: pane.can_stop,
    unread: pane.asks_unread,
    needs: t.group === "needs" || t.group === "flagged",
    pinned: t.flagged,
    since: t.since && t.since / 1000,
    stage: t.group,
    group: group ? group.name : t.group,
    group_tone: TONE_OF_STAGE[t.group] || "idle",
    mark,
    tone,
    spins: !!spins,
    words: t.says,
    remind: t.reminder && { at: t.reminder.at / 1000, note: t.reminder.note, due: t.reminder.due },
    pr: t.pr,
    ticket: t.ticket,
    note: t.note,
    tab_views: runs("read-again") ? tabViewsFrom(t, now) : null,
  };
}

// Whether the computer lets this phone run an action now, which its
// settings there may take away.
const runs = (action) => (holding.parts.actions || []).some((a) => a.name === action);

function tabsFrom() {
  const now = { tabs: [], panes: [], prompts: [], prs: [], tickets: [], notes: [], ...holding.parts };
  const groupAt = (t) => holding.groups.findIndex((g) => g.key === t.group);
  const placed = [...now.tabs].sort((a, b) => groupAt(a) - groupAt(b) || a.place - b.place);
  return placed.map((t) => tabFrom(t, now)).filter(Boolean);
}

// ── A tab's own views, and one read whole ──

const TICKET_LOOKS = { open: ["◇", "working"], working: ["⠋", "working"], done: ["✓", "passed"], dropped: ["✕", "failed"] };
const CHECK_LOOKS = { failed: ["✕", "failed"], running: ["⠋", "working"], passed: ["✓", "passed"] };
const PR_CHIPS = { merged: "landing", closed: "failed", draft: "idle", open: "passed" };
const REVIEW_CHIPS = { changes_asked: ["changes asked", "failed"], approved: ["approved", "passed"], needed: ["review needed", "needs"] };

function prLook(pr) {
  if (!pr || !pr.state || pr.state === "closed") return ["○", "idle"];
  if (pr.state === "merged") return CHECK_LOOKS.passed;
  const { passed, failed, running } = pr.checks;
  if (failed > 0 || pr.review === "changes_asked") return CHECK_LOOKS.failed;
  if (pr.in_merge_queue) return ["▲", "landing"];
  if (running > 0) return CHECK_LOOKS.running;
  return passed > 0 ? CHECK_LOOKS.passed : ["○", "idle"];
}

const afterHash = (id) => id.slice(id.lastIndexOf("#") + 1);
const isIssue = (ticket) => ticket.includes("#");

// The tab's PR, ticket and note, in that order, only those it has, each with its mark.
function tabViewsFrom(t, now) {
  const rows = [];
  if (t.pr) {
    const pr = now.prs.find((p) => p.id === t.pr);
    const [mark, tone] = prLook(pr);
    rows.push({ kind: "pr", title: "PR #" + afterHash(t.pr), line: pr ? pr.line : "", mark, tone });
  }
  if (t.ticket) {
    const ticket = now.tickets.find((k) => k.id === t.ticket);
    const [mark, tone] = TICKET_LOOKS[ticket && ticket.state] || TICKET_LOOKS.open;
    const short = isIssue(t.ticket) ? "#" + afterHash(t.ticket) : t.ticket.replace(/^project:/, "");
    rows.push({ kind: "ticket", title: "Ticket " + short, line: ticket ? ticket.line : "", mark, tone });
  }
  if (t.note) {
    const note = now.notes.find((k) => k.id === t.note);
    rows.push({ kind: "note", title: "Note", line: note ? note.title : "", mark: "✎", tone: "landing" });
  }
  return rows;
}

const againOf = (thing) => ({ failed: thing.read.failed, read_at: thing.read.at, reading: thing.read.reading, held: thing.state !== null });

function checksSaid({ passed, failed, running }) {
  const all = passed + failed + running;
  if (!all) return null;
  if (failed) return [failed + " of " + all + " failing", "failed"];
  return running ? [running + " of " + all + " running", "working"] : [all + " passed", "passed"];
}

// By name the failing and running checks, the passed ones on one line.
function checkRows(checks) {
  // One running waits, as the PR view on the computer marks it.
  const looks = { ...CHECK_LOOKS, running: ["◌", "needs"] };
  const rowOf = (state, name) => ({ mark: looks[state][0], tone: looks[state][1], name });
  const passed = checks.filter((c) => c.state === "passed");
  const rows = checks.filter((c) => c.state !== "passed").map((c) => rowOf(c.state, c.name));
  if (passed.length) rows.push(rowOf("passed", passed[0].name + (passed.length > 1 ? " and " + (passed.length - 1) + " more" : "")));
  return rows;
}

function prView({ pr, checks, text }) {
  const said = checksSaid(pr.checks);
  const review = REVIEW_CHIPS[pr.review];
  const chips = [
    pr.state && { text: pr.state, tone: PR_CHIPS[pr.state] },
    pr.in_merge_queue && { text: "in the merge queue", tone: "landing" },
    review && { text: review[0], tone: review[1] },
  ];
  return {
    heading: "PR #" + afterHash(pr.id),
    title: pr.title,
    url: pr.url,
    chips: chips.filter(Boolean),
    checks: said && { said: said[0], tone: said[1], rows: checkRows(checks) },
    body: text,
    again: againOf(pr),
  };
}

function ticketView({ ticket, text }) {
  const look = TICKET_LOOKS[ticket.state];
  return {
    heading: isIssue(ticket.id) ? "Issue #" + afterHash(ticket.id) : ticket.id.replace(/^project:/, ""),
    title: ticket.title,
    url: ticket.url,
    chips: look ? [{ text: ticket.line, tone: look[1] }] : [],
    body: text,
    read: ticket.read.at !== null || ticket.state !== null,
    again: againOf(ticket),
  };
}

// Its checklists' boxes drawn as Notes draws them.
function noteView({ note, text }) {
  const body = text.replace(/^(\s*)- \[ \] /gm, "$1- ☐ ").replace(/^(\s*)- \[[xX]\] /gm, "$1- ☑ ");
  return { heading: note.title, title: note.title, body };
}

const WHOLE_VIEWS = { pr: prView, ticket: ticketView, note: noteView };

// ── Mission control's views ──

const ITEM_LOOKS = {
  needs_you: ["●", "needs"],
  working: ["●", "working"],
  landing: ["▲", "landing"],
  passed: ["✓", "passed"],
  failed: ["✕", "failed"],
  idle: ["○", "idle"],
};

const itemLook = (view, itemState) => (view === "ci" && itemState === "working" ? ["⠹", "working"] : ITEM_LOOKS[itemState] || ITEM_LOOKS.idle);

const firstChoice = (offer, need) => ((offer.choices[need] || [])[0] || {}).value;

// An option as its menu shows it, … after one asked first, with what runs
// it: its action's name and the choice that tells it from another of that
// name. A tab, a link and a text to copy are the phone's own to act on.
function optionFrom(offer) {
  const given = {};
  for (const need of Object.keys(offer.choices)) given[need] = [firstChoice(offer, need)];
  const option = { label: offer.words, shown: offer.words + (offer.asks && !offer.words.endsWith("…") ? "…" : ""), action: offer.action, given };
  if (offer.asks) option.asks = true;
  if (offer.action === "pause-autopilot") option.pilot = "pause";
  if (offer.action === "resume-autopilot") option.pilot = "resume";
  if (offer.action === "go-to-tab") option.go = firstChoice(offer, "tab");
  if (offer.action === "open-link") option.open = firstChoice(offer, "link");
  if (offer.action === "copy") option.copy = firstChoice(offer, "text");
  return option;
}

const optionsFrom = (offers) => offers.filter((o) => o.allowed).map(optionFrom);

// When a limit starts again: in so long today, else its weekday and time.
function resetsIn(at) {
  if (!at) return "resets now";
  const s = Math.floor((at - Date.now()) / 1000);
  if (s <= 0) return "resets now";
  const h = Math.floor(s / 3600);
  if (h < 24) return "resets in " + (h ? h + "h " : "") + Math.floor((s % 3600) / 60) + "m";
  const when = new Date(at);
  const clock = when.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
  // Some engines write a narrow space before AM and PM.
  return "resets " + when.toLocaleDateString("en-US", { weekday: "short" }) + " " + clock.replace("\u202f", " ");
}

const LIMIT_TONES = { fine: "passed", near: "needs", reached: "failed" };
const TOP_TABS = 5; // the day's tabs by spend that Usage lists

function usageFrom(u) {
  return {
    limits: u.limits.map((l) => ({
      key: l.key,
      name: l.name,
      used: Math.round(l.used),
      resets: resetsIn(l.resets_at),
      pace: l.pace === null ? null : Math.round(l.pace),
      over: l.pace !== null && l.pace > 100,
      tone: LIMIT_TONES[l.state],
    })),
    today: u.spent_today,
    week: u.spent_this_week,
    tabs: u.tabs.slice(0, TOP_TABS).map((t) => {
      const pane = t.tab === null ? null : (holding.parts.panes || []).find((p) => p.tab === t.tab);
      return { pane: pane ? "%" + pane.id : null, index: t.number, name: t.name, spent: t.spent };
    }),
  };
}

function runFrom(run) {
  if (!run) return { on: false };
  const limit = run.spend_limit || 0;
  return {
    on: true,
    paused: run.paused,
    pausedAt: run.paused_at && run.paused_at / 1000,
    away: run.away,
    held: run.held,
    limited: limit > 0 && run.spent >= limit,
    weekly: run.weekly,
    slots: run.tabs_at_once,
    spent: run.spent,
    limit,
    eta: run.done_by,
    said: run.said,
  };
}

function viewFrom(v) {
  const holds = v.holds || {};
  const standing = v.standing;
  const words = (type) => (standing.type === type ? standing.words : null);
  const [mark, tone] = itemLook(v.id, v.state);
  const view = {
    key: v.id,
    title: v.title,
    line: v.line,
    needs: v.needs_you,
    mark,
    tone,
    groups: v.groups.map((g) => ({
      title: g.title,
      items: g.items.map((item) => {
        const [itemMark, itemTone] = itemLook(v.id, item.state);
        return { id: item.id, title: item.title, detail: item.detail, time: item.time, mark: itemMark, tone: itemTone, options: optionsFrom(item.offers) };
      }),
    })),
    acts: optionsFrom(v.offers),
    setup: words("needs_setup"),
    error: words("failed"),
    empty: standing.type === "failed" ? standing.empty : words("empty"),
    // One whose first look failed has yet to load.
    loaded: standing.type !== "loading" && !(standing.type === "failed" && standing.empty === null && !v.groups.length),
  };
  if (holds.type === "usage") view.usage = usageFrom(holds);
  if (holds.type === "autopilot") view.run = runFrom(holds.run);
  return view;
}

// In mission control's order; null while Settings' phone_views is off.
function viewsFrom() {
  if (!runs("pause-autopilot")) return null;
  const at = (v) => holding.views.indexOf(v.id);
  return [...(holding.parts.views || [])].sort((a, b) => at(a) - at(b)).map(viewFrom);
}

// ── A conversation's messages ──

const SPEAKERS = { showed: "look", report: "turn" };

// Another tab's name starts with its number, the tab's while it is open.
function messageFrom(m) {
  const who = SPEAKERS[m.who.type] || m.who.type;
  const numbered = m.who.type === "tab" && m.who.tab !== null && /^\d+/.exec(m.who.name);
  return {
    who,
    from: m.who.name || "",
    tab: numbered ? Number(numbered[0]) : null,
    text: m.text,
    images: m.pictures.map((p) => p.id),
    titles: m.pictures.map((p) => p.title),
    at: m.at,
    queued: m.queued,
    offset: m.place,
  };
}

const conversationOf = (pane) => holding.conversations[pane] || null;

// ── The stream it comes on, and what the app asks on it ──

// The event stream open now and what waits for an answer on it: { stream,
// name, waiting, follows (their numbers), posting, retired }. Its name, the first thing it is sent, goes with
// each thing the app says.
let line = null;
let asked = 0; // numbers what is asked, each its own
const ANSWER_MS = 60000; // how long an answer is waited for, something done longer while its stream lives
const RETIRED_WAITS = 5; // how many times that for an option of a menu, on a stream another took the place of, which may have died unheard

const PLAIN = { type: "nothing" };
const onPane = (n) => ({ type: "pane", pane: Number(n) });
function onTab(n) {
  const tab = state.tabs.find((t) => number(t) === n);
  if (!tab) throw new Error("That tab has closed.");
  return { type: "tab", tab: tab.id };
}

// The tabs whose conversations show: the open one's and the sheet's.
function follows() {
  const panes = new Set([state.open, state.menu && state.menu.sheet && state.menu.pane].filter(Boolean).map(Number));
  return [...FOLLOWED.map((type) => ({ type })), ...[...panes].map((pane) => ({ type: "conversation", pane }))];
}

let followed = ""; // the parts asked for last
const FOLLOW_AGAIN_MS = 1000; // before one that didn't go is asked for again

// Follows what shows now, asked for again until it goes. A stream still
// opening has it asked for once it can be spoken on (`hear`).
async function followShown() {
  const parts = follows();
  const wanted = JSON.stringify(parts);
  const on = line;
  if (wanted === followed || !(on && on.name)) return;
  followed = wanted;
  try {
    const number = ++asked;
    on.follows.add(number);
    await post(on, { type: "follow", request: number, parts });
    if (line === on) holdOnly(parts);
  } catch (e) {
    if (e.status === 410 && line === on) return listen();
    setTimeout(() => {
      if (line !== on || followed !== wanted) return;
      followed = "";
      followShown();
    }, FOLLOW_AGAIN_MS);
  }
}

// Lets go of the conversations no longer followed, whose changes stop
// coming: only once the computer has heard so, since it sends one it still
// follows no more than what changes in it.
function holdOnly(parts) {
  const kept = parts.map(partKey);
  for (const pane of Object.keys(holding.conversations)) if (!kept.includes("conversation:" + pane)) delete holding.conversations[pane];
}

// What the app says on a stream goes one after another, in the order it was
// said, each given up on after a while so a stalled one holds up no other.
const POST_MS = 10000;
function post(on, message) {
  const sent = on.posting.then(async () => {
    try {
      return await requestWithin("/api/say", { stream: on.name, message }, POST_MS);
    } catch (e) {
      // Refused before the computer had it.
      if (e.status === 503) e.unsure = false;
      if (e.unsure) e.message = LOST;
      throw e;
    }
  });
  on.posting = sent.catch(() => {});
  return sent;
}

// The stream once it can be spoken on.
async function streamNamed() {
  const until = Date.now() + RECONNECTING_MS;
  while (!(line && line.name)) {
    if (Date.now() > until) throw new Error("Can't reach the computer.");
    await new Promise((r) => setTimeout(r, 50));
  }
  return line;
}

// Says something and waits for the answer that carries its number.
async function say(message, again) {
  const on = await streamNamed();
  const number = ++asked;
  const answered = new Promise((resolve, reject) => {
    const isLook = message.type === "ask";
    const one = { resolve, reject, timer: null, isLook };
    // Work done on the computer answers as it ends, however long it takes.
    const isOption = message.type === "answer" || (message.on && ["view", "item"].includes(message.on.type));
    let waits = 0;
    const lives = () => (on.retired ? isOption && waits < RETIRED_WAITS : state.live);
    const wait = () => {
      waits += 1;
      one.timer = setTimeout(() => (!isLook && lives() ? wait() : lost(on, number)), ANSWER_MS);
    };
    wait();
    on.waiting.set(number, one);
  });
  answered.catch(() => {});
  try {
    // Its answer may come first, or its time run out behind one stalled.
    await Promise.race([post(on, { ...message, request: number }), answered]);
  } catch (e) {
    forget(on, number);
    // A look let go of with its stream is asked on the next.
    if (e.moved) return say(message);
    // Its stream had ended, so nothing was asked: once more on a new one.
    if (e.status !== 410 || again) throw e;
    if (line === on) listen();
    return say(message, true);
  }
  try {
    return await answered;
  } catch (e) {
    if (e.moved) return say(message);
    throw e;
  }
}

function forget(on, number) {
  const one = on.waiting.get(number);
  if (one) clearTimeout(one.timer);
  on.waiting.delete(number);
  // A stream another took the place of stays only for the answers it owes.
  if (on.retired && !on.waiting.size) on.stream.close();
  return one;
}

// No answer comes, though what was asked may have been done.
const LOST = "Lost the computer before it answered, so it may have been done: look before doing it again.";
function lost(on, number) {
  const one = forget(on, number);
  if (one) one.reject(Object.assign(new Error(LOST), { unsure: true }));
}

function answeredOn(on, message) {
  const one = forget(on, message.request);
  if (!one) return;
  const answer = message.reply || message.outcome;
  if (answer.type === "refused") one.reject(Object.assign(new Error(answer.why), { refused: true }));
  else one.resolve(answer);
}

// Reads something, holding no reload, and runs something, which does.
const askFor = async (wanted) => {
  try {
    return await say({ type: "ask", wanted });
  } catch (e) {
    // Read again at no cost, unlike something done twice.
    if (e.unsure) e.message = "Lost the computer before it answered.";
    throw e;
  }
};
const answerQuestion = (question, value) => whileSending(() => say({ type: "answer", question, answer: { type: "choice", value } }));
const runAction = (action, on, given) => whileSending(() => say({ type: "run", action, on, given: given || {} }));

// Runs what the person has said yes to on the phone already, so a question
// of the computer's own before it is answered yes.
async function runAgreed(action, on, given) {
  const outcome = await runAction(action, on, given);
  return outcome.type === "asks" ? answerQuestion(outcome.question.id, "yes") : outcome;
}

const offersOn = async (on) => (await askFor({ type: "offers", on })).offers;
const choicesOf = (offers, action, need) => ((offers.find((o) => o.action === action) || { choices: {} }).choices[need] || []);

// A picture sent or shown, by its id: a request of its own, which the
// browser keeps, so a large one holds up nothing on the stream.
const pictureAt = (id) => "/api/pictures/" + encodeURIComponent(id);

// The computer's name (phone.json's `name`, else its host name) in its own
// color, which tells this computer's app from another's on the phone.
const computerName = () => el("span", { class: "where computer" }, (state.me && state.me.computer) || "");
const hue = (tab) => "n" + (((Number(tab.index) || 1) - 1) % 11 + 1);

function ago(ms) {
  if (!ms) return "";
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (s < 60) return "now";
  if (s < 3600) return Math.round(s / 60) + "m ago";
  if (s < 86400) return Math.round(s / 3600) + "h ago";
  return new Date(ms).toLocaleDateString();
}

// The desktop's spinner (switchboard-ui's `text::SPINNER`), a frame every
// 120ms, read from the clock so a mark drawn again stays in step; every
// `.spin` on the page turns with it, and with reduced motion it holds still.
// Whether the page is drawn by a browser, which animates; the tests run this
// file in Node over a page of plain objects, where nothing moves or turns.
const moves = typeof requestAnimationFrame === "function" && typeof getComputedStyle === "function";
const SPINNER = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SPINNER_MS = 120;
const spinFrame = () => (moves && !still() ? SPINNER[Math.floor(Date.now() / SPINNER_MS) % SPINNER.length] : "⠹");
const spinner = () => el("span", { class: "spin" }, spinFrame());
if (moves) {
  setInterval(() => {
    if (document.hidden || still()) return;
    const frame = spinFrame();
    for (const node of document.querySelectorAll(".spin")) node.textContent = frame;
  }, SPINNER_MS);
}

// A tab's mark as the sidebar draws it, in its tone, turning where the
// sidebar's does (`kit::spins`): the server sends its badge's.
function markOf(tab) {
  if (tab.spins) return [spinFrame(), tab.tone + " spin"];
  return [tab.mark, tab.tone];
}

// How long until a reminder, as the sidebar says it: in 45m, in 1h 20m, in 3d.
function until(at) {
  const m = Math.max(1, Math.ceil((at * 1000 - Date.now()) / 60000));
  if (m < 60) return "in " + m + "m";
  if (m < 1440) return "in " + Math.floor(m / 60) + "h" + (m % 60 ? " " + (m % 60) + "m" : "");
  return "in " + Math.round(m / 1440) + "d";
}

// A tab's reminder in words, as the sidebar says it: the time left and the
// note, or, come due, what it is for; null with none.
function reminded(tab) {
  const r = tab.remind;
  if (!r) return null;
  if (r.due) return r.note ? "reminder: " + r.note : "reminder";
  return until(r.at) + (r.note ? " · " + r.note : "");
}

// What the drawer says a tab is doing: the question a waiting tab asks, else
// the sidebar's words for it.
function sayingOf(tab) {
  if (tab.state === "waiting" && tab.prompt) return "asks: " + tab.prompt.question;
  return tab.words;
}

// A working tab's step, its tool and argument as the server's `Doing` holds
// them ("Bash: cargo test", "Read: src/remote/turns.rs"), else "working", and how long it has worked
// this turn ("12m"), empty for a tab whose turn has ended (in the
// background) or isn't known; never the prompt that started the turn,
// which the channel already shows above.
function stepOf(tab) {
  const d = tab.doing;
  const step = d && d.tool ? (d.arg ? d.tool + ": " + d.arg : d.tool) : "working";
  const at = tab.state === "working" && tab.turn && tab.turn.at;
  return [step, at ? span(Date.now() - at) : ""];
}

// How long a stretch of milliseconds is, as the desktop says it
// (switchboard-ui's `when::span`): <1m, 12m, 1h12m, 2d3h.
function span(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const two = (big, bigUnit, small, smallUnit) => big + bigUnit + (small ? small + smallUnit : "");
  if (s < 60) return "<1m";
  if (s < 3600) return Math.floor(s / 60) + "m";
  if (s < 86400) return two(Math.floor(s / 3600), "h", Math.floor((s % 3600) / 60), "m");
  return two(Math.floor(s / 86400), "d", Math.floor((s % 86400) / 3600), "h");
}

// The channel's working line: what the tab waits on, else its step cut to
// the line's end, then how long it has worked.
function workingLine(tab) {
  if (tab.wait) return el("div", { class: "doing" }, spinner(), " " + tab.wait);
  const [step, worked] = stepOf(tab);
  const time = worked ? el("span", { class: "worked" }, " · " + worked) : null;
  // Kept counting between snapshots, which a long tool call may send none of.
  if (time) time.at = tab.turn.at;
  return el("div", { class: "doing stepping" }, spinner(), el("span", { class: "step" }, " " + step), time);
}
if (typeof setInterval === "function") {
  setInterval(() => {
    for (const node of document.querySelectorAll(".worked")) if (node.at) node.textContent = " · " + span(Date.now() - node.at);
  }, 15000);
}

// ── Pairing (board 168) and refusals (board 169) ──

function refused(title, words) {
  closeScreen();
  app.replaceChildren(
    el("div", { class: "screen" }, el("div", { class: "center" }, el("h1", {}, title), el("p", {}, words))),
  );
}

async function pair() {
  closeScreen();
  let code;
  try {
    code = await api("/api/pair", {});
  } catch (e) {
    return refused("Couldn't start pairing", String(e.message || e));
  }
  const computer = state.me.computer;
  app.replaceChildren(
    el(
      "div",
      { class: "screen" },
      el("div", { class: "head" }, el("span", { class: "title" }, "Switchboard ", computerName())),
      el(
        "div",
        { class: "center" },
        el("h1", {}, "Pair this phone"),
        el("p", {}, "Type this code in Switchboard on " + computer + ", or run ", el("code", {}, "switchboard phone pair " + code.code.replace(" ", "")), " there:"),
        el("div", { class: "code" }, code.code),
        el("p", {}, spinner(), " Waiting for the code on " + computer),
        el("p", { class: "faint" }, "The code lasts 5 minutes."),
      ),
    ),
  );
  const look = async () => {
    let r;
    try {
      r = await api("/api/pair");
    } catch (_) {
      return setTimeout(look, 2000);
    }
    if (r.state === "paired") {
      await start();
      toast("Paired with " + computer);
    } else if (r.state === "refused") {
      refused("Pairing refused", "It was refused in Switchboard, or its code went untyped for 5 minutes.");
      app.querySelector(".center").append(el("button", { class: "big", onclick: () => pair() }, "Try again"));
    } else {
      setTimeout(look, 1500);
    }
  };
  setTimeout(look, 1500);
}

// Toasts showing, which hold an update's reload until they are read.
let toasts = 0;

function toast(text, failed, hint) {
  const t = el("div", { class: "toast" + (hint ? " hint" : "") }, hint ? null : failed ? el("span", { class: "bad" }, "✕") : el("span", { class: "ok" }, "✓"), text);
  document.body.append(t);
  toasts++;
  setTimeout(() => {
    leave(t);
    toasts--;
    reloadIfFree();
  }, 3000);
}

// ── Motion (board 184): the timings are app.css's variables ──

const still = () => window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const EASE = "cubic-bezier(.2, .8, .2, 1)";
const ms = (name) => (moves ? parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name)) || 0 : 0);

// A node marked going plays app.css's leaving animation for it, then is
// taken out of the page and `then` runs; a node already out of the page, or
// one whose animation never ends, goes after the longest one would take.
function leave(node, then) {
  if (!moves) {
    node.remove();
    if (then) then();
    return;
  }
  // Going, it takes no tap or key, so a closing box's button can't be pressed twice.
  node.inert = true;
  let gone = false;
  const done = () => {
    if (gone) return;
    gone = true;
    node.remove();
    if (then) then();
  };
  node.classList.add("going");
  node.addEventListener("animationend", done);
  setTimeout(done, ms("--quick") + 100);
}

// Animations a redraw would cut short, by what they animate: the stream
// redraws the card, its explainers and the tray of images from scratch, so a
// node drawn again mid-animation takes it up where it was, its CSS animation
// started that long ago, rather than jumping to its end.
const playing = new Map(); // key → { cls, at, lasts }
function play(key, cls, lasts) {
  if (moves) playing.set(key, { cls, at: Date.now(), lasts });
}
function underWay(key) {
  const p = playing.get(key);
  if (p && Date.now() - p.at < p.lasts) return p;
  playing.delete(key);
  return null;
}
function resume(node, key) {
  const p = underWay(key);
  if (!p) return node;
  node.classList.add(p.cls);
  node.style.animationDelay = -(Date.now() - p.at) + "ms";
  return node;
}

// The colors a tab's mark or chip had last time it was drawn, by what it is
// (`row-mark:<pane>`, `head-chip:<pane>`), so one drawn again in a new
// state cross-fades from them; a tab that moved to Needs you pulses its mark once.
const looks = new Map();
function follow(node, id, needs) {
  const look = node.className;
  const was = looks.get(id);
  looks.set(id, { look, needs });
  if (!moves || !was) return node;
  // Moving to Needs you pulses the mark whether or not the mark changes (a
  // reminder coming due on an idle tab keeps its ○).
  const pulses = needs && !was.needs && node.classList.contains("mark") && !still();
  if (was.look === look && !pulses) return node;
  requestAnimationFrame(() => {
    if (!node.isConnected) return;
    if (pulses) node.animate([{ transform: "none" }, { transform: "scale(1.6)" }, { transform: "none" }], { duration: 2 * ms("--move"), easing: EASE });
    if (was.look === look) return;
    const probe = el(node.tagName, { class: was.look, style: "position:absolute;visibility:hidden" });
    document.body.append(probe);
    const from = getComputedStyle(probe);
    const to = getComputedStyle(node);
    node.animate(
      [{ color: from.color, backgroundColor: from.backgroundColor }, { color: to.color, backgroundColor: to.backgroundColor }],
      { duration: ms("--move"), easing: EASE },
    );
    probe.remove();
  });
  return node;
}

// The drawer and a tab's channel slide over each other as one opens the
// other: a tab comes in from the right over the drawer, and goes back out
// to the right off it; with reduced motion they cross-fade.
function slide(back, swap) {
  if (!moves) return swap();
  const old = app.querySelector(".screen:not(.going)");
  swap();
  const now = app.querySelector(".screen:not(.going)");
  if (!old || !now || old === now || !now.animate) return;
  old.classList.add("going");
  if (back) now.after(old);
  else now.before(old);
  const timing = { duration: ms("--slide"), easing: EASE };
  const away = still() ? { opacity: 0 } : { transform: back ? "translateX(100%)" : "translateX(-30%)", opacity: back ? 1 : 0.6 };
  const from = still() ? { opacity: 0 } : { transform: back ? "translateX(-30%)" : "translateX(100%)", opacity: back ? 0.6 : 1 };
  old.animate([{ transform: "none", opacity: 1 }, away], timing).onfinish = () => old.remove();
  now.animate([from, { transform: "none", opacity: 1 }], timing);
}

// ── A finger on the page ──

// What the computer sends is drawn only between touches: a redraw takes the
// row or button under the finger out of the page, and with it the scroll it
// started or the tap it was about to make. So from a finger going down until
// it has lifted, its tap has landed and the list it flicked has stopped, the
// draws wait, each kept once and run in the order first asked. What the
// person does draws at once.
const TOUCH_SETTLES_MS = 150; // after the finger lifts or the list last moved
const touch = { down: false, timer: null, waiting: new Set() };
const isTouched = () => touch.down || touch.timer !== null;

function betweenTouches(draw) {
  if (isTouched()) touch.waiting.add(draw);
  else draw();
}

function touchSettled() {
  clearTimeout(touch.timer);
  touch.down = false;
  touch.timer = null;
  const waiting = [...touch.waiting];
  touch.waiting.clear();
  for (const draw of waiting) draw();
  reloadIfFree();
}

function settleTouch() {
  clearTimeout(touch.timer);
  touch.timer = setTimeout(touchSettled, TOUCH_SETTLES_MS);
}

function touchLifted(e) {
  if (e.touches.length) return;
  touch.down = false;
  settleTouch();
}

document.addEventListener("touchstart", (e) => {
  clearTimeout(touch.timer);
  touch.timer = null;
  touch.down = true;
  // Heard on what was touched, since a node taken out of the page meanwhile
  // (a long press opening its sheet) still gets the touch's end, and the
  // document no longer does.
  for (const name of ["touchend", "touchcancel"]) e.target.addEventListener(name, touchLifted);
}, { capture: true, passive: true });
// A flicked list coasts on after the finger lifts.
document.addEventListener("scroll", () => { if (!touch.down && touch.timer !== null) settleTouch(); }, { capture: true, passive: true });

// ── The drawer (board 164) and its search (board 173) ──

// The words typed in the search, case aside.
const wordsOf = (q) => q.toLowerCase().split(/\s+/).filter(Boolean);
const holds = (text, words) => words.every((w) => String(text || "").toLowerCase().includes(w));
// Whether a tab's number, name, repository, branch or what it is doing hold
// every word typed, as the sidebar's / matches.
const matches = (tab, typed) => holds([tab.index, tab.name, tab.repo, tab.branch, sayingOf(tab), reminded(tab) || ""].join(" "), typed);

// The sidebar's groups holding a tab that matches, in its order: the server
// gives each tab its group.
function groups(typed, keep) {
  const all = [];
  for (const t of state.tabs) {
    if (!matches(t, typed || []) || (keep && !keep(t))) continue;
    const { stage, group: name, group_tone: tone } = t;
    const group = all.find((g) => g.stage === stage);
    if (group) group.tabs.push(t);
    else all.push({ stage, name, tone, tabs: [t] });
  }
  return all;
}

// The groups folded on this phone, by stage, kept across reloads; nothing
// of them reaches the computer.
const FOLDS = "drawer-folds";
const folds = (() => {
  try {
    return new Set(JSON.parse(localStorage.getItem(FOLDS) || "[]"));
  } catch (_) {
    return new Set();
  }
})();

function foldGroup(stage) {
  if (folds.has(stage)) folds.delete(stage);
  else folds.add(stage);
  try {
    localStorage.setItem(FOLDS, JSON.stringify([...folds]));
  } catch (_) {}
  drawer();
}

const reconnecting = () => !state.live && Date.now() < state.reconnectingUntil;

function header(...rest) {
  return el(
    "div",
    { class: "head" },
    ...rest,
    follow(
      state.live
        ? el("span", { class: "chip g" }, "live")
        : reconnecting()
          ? el("span", { class: "chip y" }, "reconnecting")
          : el("span", { class: "chip r" }, "offline"),
      "live",
    ),
  );
}

// Text with every place a word typed appears lit.
function lit(text, words) {
  const on = [...text].map(() => false);
  const lower = text.toLowerCase();
  for (const w of words) {
    for (let i = lower.indexOf(w); i >= 0; i = lower.indexOf(w, i + 1)) {
      for (let j = i; j < i + w.length; j++) on[j] = true;
    }
  }
  const parts = [];
  [...text].forEach((c, i) => {
    const last = parts[parts.length - 1];
    if (last && last[0] === on[i]) last[1] += c;
    else parts.push([on[i], c]);
  });
  return parts.map(([hit, part]) => (hit ? el("span", { class: "hit" }, part) : part));
}

// A tab matched by its repository or branch alone says which, under what
// it is doing.
function where(tab, words) {
  if (!words.length || holds([tab.index, tab.name, sayingOf(tab), reminded(tab) || ""].join(" "), words)) return null;
  const by = [["repository ", tab.repo], ["branch ", tab.branch]].filter(([, v]) => v && words.some((w) => v.toLowerCase().includes(w)));
  return el("span", { class: "sub where-line" }, by.flatMap(([what, v], i) => [i ? " · " : "", el("span", { class: "faint" }, what), ...lit(v, words)]));
}

// The search box, made once and kept across the drawer's redraws, so what
// is typed and the keyboard stay while the server's updates come in.
let searchBox = null;
function search() {
  if (searchBox) return searchBox;
  const field = el("input", { type: "search", placeholder: "Search tabs", autocomplete: "off", autocapitalize: "off", spellcheck: "false", "aria-label": "Search tabs" });
  const clear = el("button", { class: "icon ghost clear", "aria-label": "Clear the search" }, "×");
  const sync = () => clear.classList.toggle("shown", state.search !== "");
  field.addEventListener("input", () => {
    state.search = field.value;
    sync();
    drawer();
  });
  clear.addEventListener("click", () => clearSearch());
  searchBox = el("div", { class: "search" }, el("span", { class: "prompt" }, "›"), field, clear);
  searchBox.show = () => {
    if (field.value !== state.search) field.value = state.search;
    sync();
  };
  searchBox.focusField = () => field.focus();
  return searchBox;
}

function clearSearch() {
  state.search = "";
  drawer();
  search().focusField();
}

// The button asking to notify you, while the phone hasn't been asked.
let askToNotify = null;

function drawerList() {
  const words = wordsOf(state.search);
  const list = el("div", { class: "drawer" + (state.live ? "" : " off") });
  // The search covers every tab, the repository filter or not.
  const searching = words.length > 0;
  const filtered = !searching && repoFilter !== null;
  const all = groups(words, filtered ? (t) => t.repo === repoFilter : null);
  if (!state.tabs.length) list.append(el("div", { class: "empty" }, state.live || state.lastHeard ? "No tab is running Claude." : "Switchboard can't be reached on the computer."));
  else if (searching && !all.length) {
    list.append(
      el("div", { class: "empty" }, "No tab matches ", el("b", {}, state.search.trim())),
      el("button", { class: "big again", onclick: () => clearSearch() }, "Clear the search"),
    );
  } else if (filtered && !all.length) list.append(el("div", { class: "empty" }, "No Claude tab in ", el("b", {}, repoFilter), "."));
  for (const { stage, name, tone, tabs } of all) {
    // While the search has words, every group with a match shows open, and
    // its heading folds nothing, so no fold changes out of sight.
    const folded = !searching && folds.has(stage);
    const g = el(
      "div",
      { class: "group" },
      el(
        searching ? "div" : "button",
        searching
          ? { class: "label " + tone, "data-stage": stage }
          : { class: "label fold " + tone, "aria-expanded": String(!folded), "data-stage": stage, onclick: () => foldGroup(stage) },
        el("span", {}, (folded ? "▸ " : "▾ ") + name),
        el("span", {}, tabs.length),
      ),
    );
    for (const t of folded ? [] : tabs) g.append(tabRow(t, words, false));
    list.append(g);
  }
  if (filtered) list.append(...elsewhere());
  if (askToNotify) list.append(askToNotify);
  list.append(buildLine());
  return list;
}

// Filtered to a repository, the other repositories' tabs: those waiting on
// you or whose reminder has come due under Elsewhere, each naming its
// repository, so nothing that needs you is hidden; the rest under one
// Other repos line at the bottom, closed until tapped, as the sidebar folds
// them.
function elsewhere() {
  const others = state.tabs.filter((t) => t.repo !== repoFilter);
  // Waiting on you, not merely under Needs you: a pinned or finished tab
  // folds away with the rest.
  const needsYou = (t) => t.state === "waiting" || Boolean(t.remind && t.remind.due);
  const shown = others.filter(needsYou);
  const rest = others.filter((t) => !needsYou(t));
  const out = [];
  if (shown.length) {
    out.push(
      el(
        "div",
        { class: "group elsewhere" },
        el("div", { class: "label needs", "data-stage": "elsewhere" }, el("span", {}, "Elsewhere"), el("span", {}, shown.length)),
        shown.map((t) => tabRow(t, [], true)),
      ),
    );
  }
  if (rest.length) {
    out.push(
      el(
        "div",
        { class: "group other-repos" },
        el(
          "button",
          { class: "label fold idle", "aria-expanded": String(otherReposOpen), "data-stage": "other-repos", onclick: () => { otherReposOpen = !otherReposOpen; drawer(); } },
          el("span", {}, (otherReposOpen ? "▾ " : "▸ ") + "Other repos"),
          el("span", {}, rest.length),
        ),
        otherReposOpen ? rest.map((t) => tabRow(t, [], true)) : [],
      ),
    );
  }
  return out;
}

// A tab's row in the drawer, its repository named under what it is doing
// where it sits apart from the repository the drawer is filtered to.
function tabRow(t, words, named) {
  const [m, kind] = markOf(t);
  return held(
    el(
      "button",
      { class: "row" + (state.menu && state.menu.pane === number(t) ? (state.menu.sheet || state.menu.remind ? " held" : " held lifted") : ""), "aria-haspopup": "dialog", "data-pane": number(t) },
      follow(el("span", { class: "mark " + kind }, m), "row-mark:" + number(t), t.needs),
      el("span", { class: "name" }, el("span", { class: "num " + hue(t) }, lit(String(t.index), words)), lit(t.name || "", words)),
      el("span", { class: "sub" }, lit(sayingOf(t), words)),
      reminded(t) ? el("span", { class: "sub remind" }, el("span", { class: "clock", "aria-label": "Reminder" }, "⏰"), " ", lit(reminded(t), words)) : null,
      named ? el("span", { class: "sub where-line" }, el("span", { class: "faint" }, "repository "), t.repo || "none") : where(t, words),
    ),
    t,
  );
}

// ── The drawer's repository filter ──

// The repository the drawer is filtered to on this phone, or null for every
// one, kept across reloads; nothing of it reaches the computer, whose
// sidebar keeps its own filter (M-R).
const REPO = "drawer-repo";
let repoFilter = (() => {
  try {
    return localStorage.getItem(REPO) || null;
  } catch (_) {
    return null;
  }
})();
// Whether Other repos is open, which it isn't until tapped, nor once the
// filter changes.
let otherReposOpen = false;

function filterTo(repo) {
  repoFilter = repo;
  otherReposOpen = false;
  try {
    if (repo === null) localStorage.removeItem(REPO);
    else localStorage.setItem(REPO, repo);
  } catch (_) {}
  closeMenu();
}

// The repositories the open Claude tabs are in, most tabs first, each with
// its count.
function repos() {
  const counts = new Map();
  for (const t of state.tabs) if (t.repo) counts.set(t.repo, (counts.get(t.repo) || 0) + 1);
  return [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
}

// The sheet the header's repository chip opens at the screen's foot, as New
// tab's: each repository with its tab count, the one chosen lit, and Every
// repository last, which clears the filter.
function repoSheet() {
  if (state.menu) closeMenu();
  state.menu = { pane: null, asking: true };
  document.addEventListener("keydown", menuKeys);
  const option = (label, count, repo) =>
    el(
      "button",
      { class: "menu-option place" + (repo === repoFilter ? " chosen" : ""), role: "radio", "aria-checked": String(repo === repoFilter), "data-repo": repo === null ? "" : repo, onclick: () => filterTo(repo) },
      el("span", {}, label),
      el("span", { class: "where" }, count),
    );
  const box = el(
    "div",
    { class: "box sheet", role: "dialog", "aria-label": "Repository" },
    boxHead("Repository"),
    el(
      "div",
      { class: "places", role: "radiogroup", "aria-label": "Repository" },
      repos().map(([repo, n]) => option(repo, n, repo)),
      option("Every repository", state.tabs.length, null),
    ),
  );
  layer(box);
}

// ── A long press on a tab's row, which opens its sheet (board 197), and the menu a channel's ⋯ opens (board 175) ──

const HOLD_MS = 500;

// The one hold under way, kept for the whole page rather than a row:
// the drawer is drawn again whenever the workspace changes, so the row a
// finger went down on may be gone by the time it lifts or moves.
const hold = { timer: null, start: null, swallow: false };

function letGo() {
  clearTimeout(hold.timer);
  hold.timer = null;
}

document.addEventListener("pointerdown", () => { hold.swallow = false; }, true);
for (const name of ["pointerup", "pointercancel"]) document.addEventListener(name, letGo, true);
document.addEventListener(
  "pointermove",
  (e) => { if (hold.timer && Math.hypot(e.clientX - hold.start[0], e.clientY - hold.start[1]) > 10) letGo(); },
  true,
);
// The click a long press ends with opens nothing and closes nothing.
document.addEventListener(
  "click",
  (e) => {
    if (!hold.swallow) return;
    hold.swallow = false;
    e.stopPropagation();
    e.preventDefault();
  },
  true,
);

// A row's tap opens its tab, or, while its sheet shows, closes it; holding
// it, or the context menu event a screen reader's More or a keyboard's
// menu key sends, opens its sheet (board 197).
function held(row, tab) {
  row.addEventListener("pointerdown", (e) => {
    letGo();
    hold.start = [e.clientX, e.clientY];
    hold.timer = setTimeout(() => {
      hold.timer = null;
      if (state.open || state.menu) return;
      buzz();
      hold.swallow = true;
      openSheet(number(tab));
    }, HOLD_MS);
  });
  row.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    // Sent by a long press too, on Android, whose click then waits.
    const isLongPress = !!hold.timer;
    if (isLongPress && !state.menu) buzz();
    if (isLongPress) hold.swallow = true;
    letGo();
    if (!state.menu) openSheet(number(tab));
  });
  row.addEventListener("click", () => (state.menu ? closeMenu() : openTab(number(tab))));
  return row;
}

// The layer over the page the menu and its question are drawn in, on the
// body so the drawer's redraws leave it be; a tap on it outside the box,
// or Escape, closes it.
let menuLayer = null;

function closeMenu() {
  const question = state.menu && state.menu.question;
  if (question) answerQuestion(question, "no").catch(() => {});
  state.menu = null;
  followShown();
  sheetShown = null;
  if (menuLayer) leave(menuLayer);
  menuLayer = null;
  document.removeEventListener("keydown", menuKeys);
  // Never over the page an unpaired phone shows.
  if (!state.open && state.me && state.me.paired) drawer();
  // After what closed it has started its request, which then holds it.
  setTimeout(reloadIfFree, 0);
}

function menuKeys(e) {
  if (e.key === "Escape") closeMenu();
}

function openMenu(pane) {
  const tab = state.tabs.find((t) => number(t) === pane);
  if (!tab) return;
  state.menu = { pane, asking: false };
  if (!state.open) drawer();
  document.addEventListener("keydown", menuKeys);
  showMenu(tab);
  readRemindTimes(pane).catch(() => {});
}

// The veil fades in with the box rising into it; a box that takes the place
// of another (the menu's question, its sheet) rises in the veil already there.
function layer(box) {
  if (menuLayer) return menuLayer.replaceChildren(box);
  menuLayer = el("div", { class: "veil", onclick: (e) => { if (e.target === menuLayer) closeMenu(); } }, box);
  document.body.append(menuLayer);
}

function boxHead(title) {
  return el("div", { class: "box-head" }, el("span", { class: "box-title" }, title), el("button", { class: "icon", "aria-label": "Close", onclick: () => closeMenu() }, "×"));
}

// What a tab's menu offers: Mark seen on a finished tab, Pin it (Unpin it
// on a pinned tab), Clear the reminder on a tab with one, Remind me (board
// 176), then Close tab in the failed tone, as it ends the tab.
function menuChoices(tab) {
  const n = number(tab);
  const choices = [];
  if (tab.state === "done") choices.push(["Mark seen", "", () => markSeen(n)]);
  choices.push([tab.pinned ? "Unpin it" : "Pin it", "", () => pin(n, !tab.pinned)]);
  if (state.reminders && tab.remind) choices.push(["Clear the reminder", "", () => clearReminder(n)]);
  if (state.reminders) choices.push(["Remind me", "", () => remindSheet(n)]);
  if (state.open) choices.push(["New tab", "", () => newTabSheet(n)]);
  if (state.open && state.screen) choices.push(["Show the screen", "", () => (closeMenu(), openScreen(n))]);
  choices.push(["Close tab", " r", () => ask(n)]);
  return choices;
}

// The kit's box under a channel's header, from its ⋯, where Mission
// control leads it (board 187), set off by a rule, while the panel is on.
function showMenu(tab) {
  const n = number(tab);
  const options = menuChoices(tab).map(([words, tone, act]) => el("button", { class: "menu-option" + tone, role: "menuitem", onclick: act }, words));
  if (state.open && state.views) {
    options.unshift(el("button", { class: "menu-option mc", role: "menuitem", onclick: () => openPanel() }, el("span", {}, "Mission control"), el("span", { class: "go" }, "›")));
  }
  if (!options.length) return closeMenu();
  menuUnderHeader("Tab " + tab.index + " " + (tab.name || ""), "Tab " + tab.index + " · " + (tab.name || ""), options);
}

// A ⋯ menu's box, just below the header of the screen shown; one too tall to
// fit there keeps app.css's place for it, at the top clear of the status bar.
function menuUnderHeader(label, title, options) {
  const box = el("div", { class: "box menu", role: "menu", "aria-label": label }, boxHead(title), options);
  layer(box);
  const head = app.querySelector && app.querySelector(".screen:not(.going) .head");
  if (head && head.getBoundingClientRect) {
    const below = head.getBoundingClientRect().bottom + 4;
    if (below + box.offsetHeight <= window.innerHeight) box.style.top = below + "px";
  }
  if (options[0].focus) options[0].focus();
}

// ── A tab's sheet, from a long press on its row in the drawer (board 197) ──
// It rises from the screen's foot to three quarters of its height over the
// dimmed drawer: a grabber and a head (the tab's mark, number and name, what
// it is doing as a chip, ×), the tab's last turn as the channel draws it,
// from its conversation as the channel's is and drawn again as that
// changes, a question it asks ending it, and menuChoices' options fixed at
// its foot. A tap on the turn, or Enter or Space on it, opens the channel; a
// drag down on its grabber or head, a tap above it, × or Escape closes it.
// The channel's ⋯ keeps the menu under its header (`showMenu`).

const SHEET_DRAG_CLOSES = 80; // px a drag down on the sheet's top closes it past
let sheetShown = null; // { box, info, turn, options, words, drawn }: the sheet while it shows

const sheetTab = () => (state.menu && state.menu.sheet ? state.tabs.find((t) => number(t) === state.menu.pane) || null : null);

function openSheet(pane) {
  const tab = state.tabs.find((t) => number(t) === pane);
  if (!tab) return;
  state.menu = { pane, asking: false, sheet: true };
  followShown();
  if (!state.open) drawer();
  document.addEventListener("keydown", menuKeys);
  // × is made once, so it keeps its focus and its tap as the stream redraws the rest.
  const info = el("span", { class: "sheet-info" });
  const head = el("div", { class: "sheet-head" }, info, el("button", { class: "icon", "aria-label": "Close", onclick: () => closeMenu() }, "×"));
  const top = el("div", { class: "sheet-top" }, el("div", { class: "grabber", "aria-hidden": "true" }), head);
  dragDown(top);
  const n = number(tab);
  const open = () => openTab(n);
  const turn = el("div", {
    class: "turn",
    role: "button",
    tabindex: "0",
    "aria-label": "Open tab " + tab.index + "'s channel",
    onclick: open,
    onkeydown: (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      e.preventDefault();
      open();
    },
  });
  const options = el("div", { class: "sheet-options", role: "menu", "aria-label": "Tab " + tab.index + "'s options" });
  const box = el("div", { class: "box tab-sheet", role: "dialog", "aria-label": "Tab " + tab.index + " " + (tab.name || "") }, top, turn, options);
  sheetShown = { box, info, turn, options, words: null, drawn: false };
  layer(box);
  drawSheet();
  const first = options.children[0];
  if (first && first.focus) first.focus();
  readRemindTimes(pane).catch(() => {});
}

// A drag down on the sheet's top follows the finger, and past
// SHEET_DRAG_CLOSES closes it; short of that it springs back. One that
// starts on × is the button's tap, and a finger moving less than a tap
// may moves nothing.
function dragDown(top) {
  let from = null;
  let dragging = false;
  const moved = (e) => Math.max(0, e.clientY - from);
  top.addEventListener("pointerdown", (e) => {
    const onButton = e.target && e.target.closest && e.target.closest("button");
    from = onButton ? null : e.clientY;
    dragging = false;
  });
  top.addEventListener("pointermove", (e) => {
    if (from === null || !sheetShown) return;
    if (!dragging && moved(e) <= TAP_SLOP) return;
    if (!dragging && top.setPointerCapture && e.pointerId !== undefined) top.setPointerCapture(e.pointerId);
    dragging = true;
    sheetShown.box.style.transition = "none";
    sheetShown.box.style.transform = "translateY(" + moved(e) + "px)";
  });
  const end = (e) => {
    if (from === null) return;
    const far = dragging && moved(e) > SHEET_DRAG_CLOSES;
    from = null;
    dragging = false;
    if (!sheetShown) return;
    sheetShown.box.style.transition = "";
    // Dragged far, it slides out from where the finger left it.
    if (far) return closeMenu();
    sheetShown.box.style.transform = "";
  };
  top.addEventListener("pointerup", end);
  top.addEventListener("pointercancel", (e) => end(Object.assign({}, e, { clientY: from })));
}

function drawSheet() {
  const m = state.menu;
  if (!m || !m.sheet || m.asking || !sheetShown) return;
  const tab = sheetTab();
  if (!tab) return closeMenu();
  const s = sheetShown;
  const list = s.turn;
  const atEnd = !s.drawn || list.scrollTop + list.clientHeight >= list.scrollHeight - 40;
  s.info.replaceChildren(...sheetInfo(tab));
  const card = tab.prompt ? askedCard(tab.prompt) : null;
  const read = conversationOf(m.pane);
  const messages = read && read.messages.map(messageFrom);
  const unread = state.live || reconnecting() ? "Reading its last turn…" : "Couldn't read its last turn. Tap to open the channel.";
  const turn = !messages ? [el("div", { class: "empty" }, unread)] : messages.length ? lastTurn(tab, messages) : [el("div", { class: "empty" }, "No turn yet.")];
  list.replaceChildren(...turn, ...[card].filter(Boolean));
  // The options drawn again only when they change, so the one focused keeps it.
  const choices = menuChoices(tab);
  const words = choices.map(([w]) => w).join("\n");
  if (words !== s.words) {
    s.options.replaceChildren(...choices.map(([w, tone, act]) => el("button", { class: "menu-option" + tone, role: "menuitem", onclick: act }, w)));
    s.words = words;
  }
  if (messages) s.drawn = true;
  if (atEnd) list.scrollTop = list.scrollHeight;
}

// The head's tab: its mark, number and name, and what it is doing as a chip.
function sheetInfo(tab) {
  const [mark, kind] = markOf(tab);
  const worked = stepOf(tab)[1];
  const chip = tab.state === "waiting" ? ["needs you", "y"] : tab.state === "done" ? ["done", "g"] : tab.state === "working" ? ["working" + (worked ? " " + worked : ""), "b"] : tab.state === "background" ? ["working", "b"] : ["idle", ""];
  return [
    el("span", { class: "mark " + kind }, mark),
    el("span", { class: "name" }, el("span", { class: "num " + hue(tab) }, tab.index), " " + (tab.name || "")),
    el("span", { class: "chip " + chip[1] }, chip[0]),
  ];
}

// The last turn of a tab's messages, grouped as the channel groups them:
// what started it, Claude's steps one dim line each, the working mark on the
// last while the tab still works with no reply after it, and its words.
// Nothing in it is a control of its own, the whole turn being the button
// that opens the channel.
function lastTurn(tab, messages) {
  let at = 0;
  messages.forEach((m, i) => {
    if (starts(m) && !m.queued) at = i;
  });
  // A turn started with nothing said (`turn`) shows none of it.
  const turn = messages.slice(at).filter((m) => m.who !== "turn");
  const lastTool = turn.map((m) => m.who).lastIndexOf("tool");
  // An API error ends the turn as a reply does, though the tab may still read working.
  const replied = turn.slice(lastTool + 1).some((m) => m.who === "claude" || m.who === "error");
  const running = tab.state === "working" && lastTool >= 0 && !replied;
  return turn.map((m, i) => {
    if (m.who === "tool" || m.who === "task") {
      const now = running && i === lastTool;
      return el("div", { class: "msg" }, el("span"), el("div", { class: "tool" + (now ? " running" : "") }, now ? spinner() : null, now ? " " + m.text : m.text));
    }
    if (m.who === "error") return el("div", { class: "msg" }, el("span"), el("div", { class: "error" }, m.text));
    if (m.who === "look") {
      const n = (m.images || []).length;
      return el("div", { class: "msg" }, el("span"), el("div", { class: "tool" }, "Showed " + (n === 1 ? "a picture" : n + " pictures")));
    }
    const prev = turn[i - 1];
    const same = prev && prev.who === m.who && (m.who !== "tab" || prev.from === m.from);
    const who = m.who === "you" ? "You" : m.who === "tab" ? m.from || "Another tab" : "Claude";
    const speaker = m.who === "tab" ? "tab" : m.who === "you" ? "you" : "claude";
    const when = el("span", { class: "when" }, ago(m.at));
    const pictures = (m.images || []).length;
    // Pictures sent are a dim line, as a look's are: the channel shows them.
    const sent = pictures ? el("div", { class: "tool" }, (m.who === "you" ? "Sent " : "Showed ") + (pictures === 1 ? "a picture" : pictures + " pictures")) : null;
    const body = !m.text ? null : m.who === "claude" && md ? unlinked(markdown(m.text)) : el("div", { class: "body" }, m.text);
    return el(
      "div",
      { class: "msg" },
      same ? el("span") : el("span", { class: "avatar " + speaker }, m.who === "tab" ? (m.tab ? String(m.tab) : "↪") : who[0]),
      same ? null : el("div", {}, el("span", { class: "who" }, who), when),
      body,
      sent,
    );
  });
}

// Claude's words with each link a plain span, so a tap on one opens the
// channel as the rest of the turn does rather than the link too.
function unlinked(node) {
  for (const a of Array.from(node.querySelectorAll("a"))) a.replaceWith(el("span", { class: "link" }, ...Array.from(a.childNodes)));
  return node;
}

// A question the tab asks, as the channel's card draws it, read only: its
// choices in a dim line, and where to answer it.
function askedCard(p) {
  const options = p.options.filter((o) => o.n !== p.free).map((o) => o.label);
  return el(
    "div",
    { class: "card asked" },
    el("div", { class: "top" }, el("span", {}, "● Waiting on you")),
    el("div", { class: "question" }, p.question || "Claude asks"),
    options.length ? el("div", { class: "choices" }, options.join(" · ")) : null,
    el("div", { class: "go" }, "Answer in the channel ›"),
  );
}

// The question Close tab asks first, as every yes/no question asks (board
// 186): [Y/n] after it, No at the left and Close (the yes) lit at the right;
// only Close closes the tab.
function ask(n) {
  const tab = state.tabs.find((t) => number(t) === n);
  if (!tab) return closeMenu();
  state.menu = { pane: n, asking: true };
  // Its row lifted over the veil beside the question, as the sheet leaves it under it.
  if (!state.open) drawer();
  const yes = el("button", { class: "option lit", onclick: () => closeTab(n) }, "Close");
  const box = el(
    "div",
    { class: "box ask", role: "alertdialog", "aria-label": "Close tab" },
    boxHead("Close tab"),
    el("div", { class: "question" }, el("b", {}, "Close tab " + tab.index + " " + (tab.name || "") + "? "), el("span", { class: "dim" }, "[Y/n]")),
    el("div", { class: "dim" }, "Its Claude and its panes end."),
    el("div", { class: "answers" }, el("button", { class: "option", onclick: () => closeMenu() }, "No"), yes),
  );
  layer(box);
  if (yes.focus) yes.focus();
}

// The drawer's ⋯: what concerns this phone itself rather than a tab.
function phoneMenu() {
  state.menu = { pane: null, asking: false };
  document.addEventListener("keydown", menuKeys);
  const options = [el("button", { class: "menu-option r", role: "menuitem", onclick: () => askDisconnect() }, "Disconnect this phone")];
  menuUnderHeader("This phone", "This phone", options);
}

// The question Disconnect this phone asks first, as Close tab's does: No at
// the left, Disconnect lit at the right; only Disconnect unpairs it, and the
// pairing screen follows, its Pair again waiting for a tap.
function askDisconnect() {
  state.menu = { pane: null, asking: true };
  const computer = state.me.computer;
  const yes = el("button", { class: "option lit", onclick: () => disconnect() }, "Disconnect");
  const box = el(
    "div",
    { class: "box ask", role: "alertdialog", "aria-label": "Disconnect this phone" },
    boxHead("Disconnect this phone"),
    el("div", { class: "question" }, el("b", {}, "Disconnect this phone from " + computer + "? "), el("span", { class: "dim" }, "[Y/n]")),
    el("div", { class: "dim" }, "It is unpaired and its pushes stop; pairing again takes a code typed on " + computer + "."),
    el("div", { class: "answers" }, el("button", { class: "option", onclick: () => closeMenu() }, "No"), yes),
  );
  layer(box);
  if (yes.focus) yes.focus();
}

async function disconnect() {
  closeMenu();
  try {
    const r = await api("/api/disconnect", { device: state.me.device });
    toast(r.said);
  } catch (e) {
    return toast(String(e.message || e), true);
  }
  // Unpaired, the stream ends and nothing draws over the pairing screen,
  // which waits for a tap: pairing by itself would open a box on the
  // computer nobody asked for.
  state.me.paired = false;
  state.open = null;
  stopListening();
  putAway();
  unpaired("This phone was disconnected");
}

// An unpaired phone's screen, after a disconnect or a revoke on the
// computer (the cookie it still carries says so as the app opens again):
// pairing starts only from its Pair again, so nothing opens a box on the
// computer by itself.
function unpaired(title) {
  closeScreen();
  app.replaceChildren(
    el(
      "div",
      { class: "screen" },
      el(
        "div",
        { class: "center" },
        el("h1", {}, title),
        el("p", {}, "It is no longer paired with " + state.me.computer + ". Pair it again to carry on."),
        el("button", { class: "big", onclick: () => pair() }, "Pair again"),
      ),
    ),
  );
}

// The question the composer's ■ asks first, as Close tab's does: No at the
// left, Stop lit at the right; only Stop stops the turn, as Esc does.
function askStop(n) {
  const tab = state.tabs.find((t) => number(t) === n);
  if (!tab) return;
  state.menu = { pane: n, asking: true };
  document.addEventListener("keydown", menuKeys);
  const yes = el("button", { class: "option lit", onclick: () => stopTab(n) }, "Stop");
  const box = el(
    "div",
    { class: "box ask", role: "alertdialog", "aria-label": "Stop" },
    boxHead("Stop"),
    el("div", { class: "question" }, el("b", {}, "Stop tab " + tab.index + "'s Claude? "), el("span", { class: "dim" }, "[Y/n]")),
    el("div", { class: "dim" }, "Its turn ends where it is, as Esc does."),
    el("div", { class: "answers" }, el("button", { class: "option", onclick: () => closeMenu() }, "No"), yes),
  );
  layer(box);
  if (yes.focus) yes.focus();
}

async function stopTab(n) {
  closeMenu();
  try {
    toast((await runAgreed("stop", onPane(n))).say);
  } catch (e) {
    toast(String(e.message || e), true);
  }
}

// The sheet Remind me opens at the screen's foot (board 176): When, the
// workspace's five times each with the clock time it means, or one typed,
// which the computer reads; What for, optional. Set, at the right as the
// affirmative choice is, sets it, a typed time over a chosen one; a time the
// computer can't read is answered under the field and the sheet stays open.
// On a tab with a reminder it is Change the reminder, its note filled in.
async function remindSheet(n) {
  const tab = state.tabs.find((t) => number(t) === n);
  if (!tab) return closeMenu();
  // A sheet over the rows, as the tab's is, so its row stays under the veil.
  state.menu = { pane: n, asking: true, remind: true };
  const change = !!tab.remind;
  let chosen = "";
  const typed = el("input", { type: "text", class: "field", placeholder: "45m, 3pm, tue 9am, nov 20", autocomplete: "off", autocapitalize: "off", spellcheck: "false", "aria-label": "Or type a time" });
  const note = el("input", { type: "text", class: "field", placeholder: "a note for when it comes due", autocomplete: "off", "aria-label": "What for" });
  note.value = change ? tab.remind.note || "" : "";
  const refused = el("div", { class: "refused", role: "alert" });
  // The chosen time lit, a yellow › before it, as a menu's chosen option.
  let offered = [];
  let times = [];
  const list = el("div", { class: "times", role: "radiogroup", "aria-label": "When" });
  const offer = (all) => {
    offered = all;
    times = offered.map((t) =>
      el("button", { class: "menu-option time", role: "radio", "aria-checked": "false", onclick: () => choose(t.label) }, el("span", {}, t.label), el("span", { class: "clock-time" }, t.clock)),
    );
    list.replaceChildren(...times);
    light(chosen);
  };
  function choose(label) {
    light(label);
    typed.value = "";
  }
  function light(label) {
    chosen = label;
    times.forEach((o, i) => {
      const on = offered[i].label === label;
      o.className = "menu-option time" + (on ? " chosen" : "");
      o.setAttribute("aria-checked", String(on));
    });
  }
  const setIt = () => setReminder(n, (typed.value || "").trim() || chosen, note.value || "", refused);
  const set = el("button", { class: "option lit", onclick: setIt }, "Set");
  typed.addEventListener("keydown", (e) => { if (e.key === "Enter") setIt(); });
  // A time typed takes the place of the one chosen, which goes dark.
  typed.addEventListener("input", () => { if (chosen) light(""); });
  const box = el(
    "div",
    { class: "box sheet", role: "dialog", "aria-label": (change ? "Change the reminder for tab " : "Remind me about tab ") + tab.index + " " + (tab.name || "") },
    boxHead(change ? "Change the reminder" : "Remind me"),
    el("div", { class: "question" }, el("b", {}, (change ? "for tab " : "about tab ") + tab.index + " " + (tab.name || ""))),
    change ? el("div", { class: "dim" }, "⏰ " + reminded(tab)) : null,
    el("div", { class: "label d" }, "When"),
    list,
    el("div", { class: "input" }, el("span", { class: "prompt" }, "›"), typed),
    refused,
    el("div", { class: "label d" }, el("span", {}, "What for"), el("span", { class: "faint" }, "optional")),
    el("div", { class: "input" }, el("span", { class: "prompt" }, "›"), note),
    el("div", { class: "answers" }, el("button", { class: "option", onclick: () => closeMenu() }, "Cancel"), set),
  );
  offer(state.remindTimes);
  layer(box);
  // The clock times as they are now, in place of those last asked.
  const wereOffered = JSON.stringify(offered);
  try {
    await readRemindTimes(n);
    if (JSON.stringify(state.remindTimes) !== wereOffered) betweenTouches(() => offer(state.remindTimes));
  } catch (e) {
    // With none to choose, why; one can still be typed.
    if (!offered.length) betweenTouches(() => (refused.textContent = String(e.message || e)));
  }
}

async function readRemindTimes(n) {
  if (!state.reminders) return;
  const times = choicesOf(await offersOn(onTab(n)), "remind", "when");
  state.remindTimes = times.map((c) => ({ label: c.value, clock: c.detail }));
}

// The sheet New tab opens at the screen's foot, as Remind me's, in two
// screens. The first is Where: the directories M-t offers on the computer
// (src/remote/places.rs), pressed in the tab it was opened from (`pane`,
// its number) or, from the drawer (null), in the home, each its path, and
// Cancel. Tapping one moves on to the second, which shows it at the top
// (tapped, back to the list), First prompt, optional, and Cancel and Start,
// at the right as the affirmative choice is, which asks first; the computer
// refuses a place it doesn't list.
async function newTabSheet(pane, typed, read) {
  if (state.menu) closeMenu();
  state.menu = { pane: null, asking: true };
  document.addEventListener("keydown", menuKeys);
  const list = el("div", { class: "places", "aria-label": "Where" }, el("div", { class: "dim" }, "Reading the places…"));
  const refused = el("div", { class: "refused", role: "alert" });
  layer(
    el(
      "div",
      { class: "box sheet", role: "dialog", "aria-label": "New tab" },
      boxHead("New tab"),
      el("div", { class: "label d" }, "Where"),
      list,
      refused,
      el("div", { class: "answers" }, el("button", { class: "option", onclick: () => closeMenu() }, "Cancel")),
    ),
  );
  let places = read;
  try {
    if (!places) places = choicesOf(await offersOn(pane ? onTab(pane) : PLAIN), "new-claude", "place").map((c) => c.value);
  } catch (e) {
    return betweenTouches(() => {
      list.replaceChildren();
      refused.replaceChildren(el("span", {}, String(e.message || e)));
    });
  }
  const options = places.map((place) =>
    el("button", { class: "menu-option dir", onclick: () => newTabPrompt(pane, place, typed, places) }, el("span", { class: "path" }, LRM + place + LRM)),
  );
  betweenTouches(() => list.replaceChildren(...(options.length ? options : [el("div", { class: "dim" }, "No places yet: run Claude in a directory on the computer first.")])));
}

// New tab's second screen: the directory chosen, which goes back to the
// list when tapped, the list as it was read and what was typed kept, then
// First prompt and Start.
function newTabPrompt(pane, place, typed, places) {
  const prompt = el("input", { type: "text", class: "field", placeholder: "what Claude starts on", autocomplete: "off", "aria-label": "First prompt" });
  prompt.value = typed || "";
  const start = () => askStart(place, prompt.value || "", pane);
  prompt.addEventListener("keydown", (e) => { if (e.key === "Enter") start(); });
  layer(
    el(
      "div",
      { class: "box sheet", role: "dialog", "aria-label": "New tab" },
      boxHead("New tab"),
      el("div", { class: "label d" }, "Where"),
      el("button", { class: "menu-option dir chosen", "aria-label": "Where: " + place + ", choose another", onclick: () => newTabSheet(pane, prompt.value, places) }, el("span", { class: "path" }, LRM + place + LRM)),
      el("div", { class: "label d" }, el("span", {}, "First prompt"), el("span", { class: "faint" }, "optional")),
      el("div", { class: "input" }, el("span", { class: "prompt" }, "›"), prompt),
      el("div", { class: "answers" }, el("button", { class: "option", onclick: () => closeMenu() }, "Cancel"), el("button", { class: "option lit", onclick: start }, "Start")),
    ),
  );
  if (prompt.focus) prompt.focus();
}

// Left-to-right marks around a path drawn right to left, so its `~/` or `/`
// stays at its start while a long one is cut from the left.
const LRM = "\u200e";

// The question Start asks first (board 186): No at the left, Start lit at
// the right; only Start opens the tab.
function askStart(place, prompt, pane) {
  const yes = el("button", { class: "option lit", onclick: () => openPlace(place, prompt, pane) }, "Start");
  const box = el(
    "div",
    { class: "box ask", role: "alertdialog", "aria-label": "Start Claude" },
    boxHead("New tab"),
    el("div", { class: "question" }, el("b", {}, "Start Claude in " + place + "? "), el("span", { class: "dim" }, "[Y/n]")),
    prompt.trim() ? el("div", { class: "dim" }, "With “" + prompt.trim() + "”") : null,
    el("div", { class: "answers" }, el("button", { class: "option", onclick: () => closeMenu() }, "No"), yes),
  );
  layer(box);
  if (yes.focus) yes.focus();
}

async function openPlace(place, prompt, pane) {
  closeMenu();
  const opened = state.tabsOpened;
  try {
    const words = prompt.trim();
    const done = await runAgreed("new-claude", pane ? onTab(pane) : PLAIN, { place: [place], ...(words ? { words: [words] } : {}) });
    buzz();
    toast("Started Claude in " + place);
    // Its channel opens once the stream lists it as a Claude tab, unless
    // you went to another tab while it was started.
    if (state.tabsOpened !== opened || !done.go) return;
    state.opening = { tab: done.go.tab, until: Date.now() + OPENING_MS };
    betweenTouches(openOpened);
  } catch (e) {
    toast(String(e.message || e), true);
  }
}

// How long the app waits for a tab it opened to be listed before giving up
// on going to it, so one whose Claude never started isn't jumped to later.
const OPENING_MS = 60000;

// The tab opened from the phone's channel, once the stream lists it, and
// only while nothing would be lost by leaving the screen shown: a draft or
// images in the composer, or a menu, a question or a sheet open.
function openOpened() {
  const o = state.opening;
  if (!o) return false;
  if (Date.now() > o.until) {
    state.opening = null;
    return false;
  }
  const field = app.querySelector(".composer textarea");
  const drafting = (!!field && field.value.trim() !== "") || state.chosen.length > 0;
  const tab = state.tabs.find((t) => t.id === o.tab);
  if (drafting || state.menu || screenShown || !tab) return false;
  openTab(number(tab));
  return true;
}

// The tab the app started for, once the first tabs come, unless something
// else has been opened since.
function openWanted() {
  const n = state.wanted;
  state.wanted = null;
  if (!n || state.open || state.menu || state.panel || !state.tabs.some((t) => number(t) === n)) return false;
  openTab(n);
  return true;
}

async function setReminder(n, when, note, refused) {
  if (!when) {
    refused.replaceChildren(el("span", {}, "Choose a time, or type one."));
    return;
  }
  try {
    const words = note.trim();
    const done = await runAction("remind", onTab(n), { when: [when], ...(words ? { words: [words] } : {}) });
    betweenTouches(closeMenu);
    toast(done.say);
  } catch (e) {
    betweenTouches(() => refused.replaceChildren(el("span", {}, String(e.message || e))));
  }
}

async function clearReminder(n) {
  closeMenu();
  try {
    toast((await runAction("clear-reminder", onTab(n))).say);
  } catch (e) {
    toast(String(e.message || e), true);
  }
}

async function markSeen(n) {
  closeMenu();
  try {
    await runAction("mark-seen", onTab(n));
  } catch (e) {
    toast(String(e.message || e), true);
  }
}

async function pin(n, on) {
  closeMenu();
  try {
    await runAction(on ? "flag" : "unflag", onTab(n));
  } catch (e) {
    toast(String(e.message || e), true);
  }
}

async function closeTab(n) {
  closeMenu();
  try {
    const done = await runAgreed("close-tab", onTab(n));
    betweenTouches(() => {
      state.tabs = state.tabs.filter((t) => number(t) !== n);
      render();
    });
    toast(done.say);
  } catch (e) {
    toast(String(e.message || e), true);
  }
}

// `followsRows` for what the computer sent, which leaves the rows on screen
// where they were; what the person did (a group folded, a word typed) leaves
// the scroll, so the heading tapped stays under the finger.
function drawer(followsRows) {
  state.whole = false;
  const screen = app.querySelector(".screen.drawer-screen:not(.going)");
  // Measured before the parts are made, which takes the button asking to
  // notify you out of the list on screen and would cut its scroll short.
  const shownList = screen && screen.querySelector(".drawer");
  const before = shownList ? rowPlaces(shownList) : null;
  const { box, head, offline, list } = drawerParts();
  // The drawer already showing: everything but the search box drawn again,
  // since taking a focused field out of the page closes the keyboard.
  if (screen && screen.contains(box)) {
    const old = shownList;
    // The heading or row with the keyboard's focus keeps it in the list drawn
    // again, so Enter on a heading can fold and unfold it in turn.
    const had = document.activeElement;
    const focused = old && had && old.contains(had) && had.getAttribute ? ["data-stage", "data-pane"].find((k) => had.getAttribute(k) !== null) : null;
    const key = focused ? "[" + focused + "=\"" + had.getAttribute(focused) + "\"]" : null;
    screen.querySelector(".head").replaceWith(head);
    screen.querySelector(".offline-slot").replaceWith(offline);
    // The list itself stays, with new rows in it, so it keeps its scroll.
    if (old) {
      old.className = list.className;
      old.replaceChildren(...list.children);
      if (followsRows) keepPlace(old, before);
      else scrollListTo(old, before.top);
    } else screen.append(list);
    const again = key && (old || list).querySelector(key);
    if (again) again.focus({ preventScroll: true });
    return;
  }
  app.replaceChildren(drawerScreen({ box, head, offline, list }));
}

// Where a list is scrolled to and where each row on screen sits in it.
function rowPlaces(list) {
  const top = list.scrollTop;
  const places = new Map();
  for (const row of list.querySelectorAll(".row")) {
    const at = row.offsetTop - list.offsetTop;
    if (at + row.offsetHeight > top && at < top + list.clientHeight) places.set(row.getAttribute("data-pane"), at);
  }
  return { top, places };
}

// A list drawn again shows the rows it showed: scrolled by how far most of
// them moved, so a tab changing groups above moves nothing on screen and one
// that left the screen isn't followed. At its top it stays there.
function keepPlace(list, { top, places }) {
  const moved = new Map();
  if (top > 0) {
    for (const row of list.querySelectorAll(".row")) {
      const was = places.get(row.getAttribute("data-pane"));
      if (was === undefined) continue;
      const by = row.offsetTop - list.offsetTop - was;
      moved.set(by, (moved.get(by) || 0) + 1);
    }
  }
  const [by] = [...moved].sort((a, b) => b[1] - a[1] || Math.abs(a[0]) - Math.abs(b[0]))[0] || [0];
  scrollListTo(list, top + by);
}

// Set only when it differs, since setting it stops a list that is moving.
function scrollListTo(list, top) {
  if (list.scrollTop !== top) list.scrollTop = top;
}

function drawerScreen({ box, head, offline, list } = drawerParts()) {
  return el("div", { class: "screen drawer-screen" }, head, box, offline, list);
}

function drawerParts() {
  const box = search();
  box.show();
  const head = header(
    el("span", { class: "title" }, "Switchboard ", computerName()),
    el("button", { class: "repo-chip", "aria-haspopup": "dialog", "aria-label": "Filter by repository", onclick: () => repoSheet() }, el("span", { class: "chip" + (repoFilter ? " b" : "") }, repoFilter || "All repos")),
    el("button", { class: "icon new-tab", "aria-label": "New tab", onclick: () => newTabSheet(null) }, "+"),
    el("button", { class: "icon phone-menu", "aria-label": "This phone's menu", "aria-haspopup": "menu", onclick: () => phoneMenu() }, "⋯"),
  );
  const offline = el("div", { class: "offline-slot" }, state.live ? null : el("div", { class: "offline-line" }, reconnecting() ? "Reconnecting…" : (state.lastHeard ? "Last heard " + ago(state.lastHeard) : "Not heard from yet") + " · trying again"));
  return { box, head, offline, list: drawerList() };
}

// ── A tab's channel (board 165), its prompt card (166) and composer (167) ──

const current = () => state.tabs.find((t) => number(t) === state.open);

// The tab's name at the top, cut to one line; a tap shows a name too long for
// it whole, wrapped, and a second folds it back.
function title(tab) {
  const node = el(
    "button",
    { class: "title" + (state.whole ? " whole" : ""), "aria-expanded": String(state.whole) },
    el("span", { class: "num " + hue(tab) }, tab.index),
    " ",
    tab.name,
  );
  node.addEventListener("click", () => {
    const cut = node.scrollWidth > node.clientWidth;
    if (!state.whole && !cut) return;
    state.whole = !state.whole;
    render();
  });
  return node;
}

function drop(i) {
  URL.revokeObjectURL(state.chosen[i].url);
  state.chosen.splice(i, 1);
  setTimeout(reloadIfFree, 0);
}

function openTab(n) {
  // Gone to a tab, by the user or as one opened from the phone is listed:
  // nothing to go to after.
  state.opening = null;
  // A diagram shown whole, and the screen, were the tab's before.
  if (wholeShown) wholeShown.remove();
  closeScreen();
  state.tabsOpened++;
  if (state.menu) closeMenu();
  // A view open over it (a push tapped meanwhile) closes first, its step in
  // the page's history taken back, so the tab is named on the page's own.
  const overAView = history.state && history.state.view;
  if (overAView) return closePanel(() => openTab(n));
  state.open = n;
  state.wanted = null;
  state.messages = [];
  state.turnsLoaded = false;
  state.from = 0;
  state.earlier = false;
  state.conversation = "";
  state.taken = null;
  state.loadingEarlier = false;
  state.answered = null;
  state.error = "";
  state.maybeSent = null;
  state.unfolded = new Set();
  state.turnKeys = [];
  while (state.chosen.length) drop(0);
  state.full = null;
  state.whole = false;
  setAddress(n);
  followShown();
  slide(false, () => render());
  takeTurns();
}

const renderAtEnd = () => render(true);

// The open tab's conversation as it is held now, drawn when it differs
// from the one drawn last: its turns' first is what marks a finished tab
// seen.
function takeTurns() {
  const n = state.open;
  const read = n && conversationOf(n);
  if (!read || read === state.taken) return;
  state.taken = read;
  const messages = read.messages.map(messageFrom);
  // The turns loaded by scrolling up stay, the ones since taken from where
  // the computer's start; a new conversation in the pane starts the channel
  // again.
  // Only while what is held reaches where they start: after more turns than
  // the computer sends whole (the phone asleep a while), the channel starts again.
  const reaches = state.messages.some((m) => m.offset !== undefined && m.offset >= read.from);
  const isSame = state.turnsLoaded && read.id === state.conversation;
  // The pictures Claude shows turned off (or on) on the computer: the turns
  // loaded by scrolling up hold them too, so none stay.
  const isTurned = isSame && read.shows_pictures !== state.showsPictures;
  // One of Claude's shown whole goes with them.
  if (isTurned && state.messages.some((m) => m.who === "look" && m.images.includes(state.full))) state.full = null;
  const keeps = isSame && !isTurned && read.from > state.from && reaches;
  // Taken again, a channel scrolled up to read stays where it is.
  const startsAgain = !isSame || (read.from > state.from && !keeps);
  const sent = isSame ? stillSending(messages) : [];
  if (keeps) state.messages = state.messages.filter((m) => m.offset !== undefined && m.offset < read.from).concat(messages, sent);
  else {
    state.messages = messages.concat(sent);
    // More of it may be loaded than the computer sends whole.
    state.from = read.from;
    state.earlier = read.earlier;
    state.conversation = read.id;
    state.showsPictures = read.shows_pictures;
  }
  takeMaybeSent();
  const isFirst = !state.turnsLoaded;
  state.turnsLoaded = true;
  betweenTouches(startsAgain ? renderAtEnd : render);
  betweenTouches(wantEarlier);
  const tab = current();
  if (isFirst && tab && tab.state === "done") runAction("mark-seen", onTab(n)).catch(() => {});
}

// A message whose answer was lost, found in the channel: it went, so the
// composer lets go of what it was given back.
function takeMaybeSent() {
  const maybe = state.maybeSent;
  if (!maybe) return;
  const isIt = (m) => m.who === "you" && m.offset > maybe.after && m.text.trim() === maybe.text.trim();
  if (!state.messages.some(isIt)) return;
  state.maybeSent = null;
  state.error = "";
  betweenTouches(() => shown && shown.composer.went(maybe));
}

// The phone's own copies of what it just sent that the computer's messages
// don't hold yet: each is let go of once one of yours follows where the
// conversation was as it was sent, or after a while.
const SENT_COPY_MS = 60000;
function stillSending(messages) {
  const taken = new Set();
  return state.messages.filter((m) => {
    if (!m.sent) return false;
    const its = messages.find((x) => x.who === "you" && x.offset > m.after && !taken.has(x.offset));
    if (its) taken.add(its.offset);
    return !its && Date.now() - m.at < SENT_COPY_MS;
  });
}

// The turns before the earliest shown (issue 356), asked for as the channel
// is scrolled to its top, inserted above with what is on screen kept in
// place (`shown.grew`).
async function loadEarlier() {
  const n = state.open;
  if (!n || !state.turnsLoaded || !state.earlier || state.loadingEarlier) return;
  const { from, conversation } = state;
  state.loadingEarlier = true;
  // The line alone, since the finger may still be on the turns.
  drawAbove();
  // Taken only while the channel still starts where it was asked from, in
  // the same conversation; a failure is asked again on the next scroll,
  // never at once, so a computer out of reach isn't asked over and over.
  let took = false;
  try {
    const r = await askFor({ type: "earlier", pane: Number(n), before: from });
    if (state.open === n && state.from === from && state.conversation === conversation) {
      state.messages = r.messages.map(messageFrom).concat(state.messages);
      state.from = r.from;
      state.earlier = r.earlier;
      if (shown) shown.grew = true;
      took = true;
    }
  } catch (_) {
    // Left for the next scroll.
  }
  // Still loading until they are drawn, so a scroll meanwhile asks for no more.
  betweenTouches(() => {
    if (state.open !== n) return;
    state.loadingEarlier = false;
    render();
    if (took) wantEarlier();
  });
}

// How near the channel's top a scroll asks for the turns before.
const EARLIER_PX = 200;

// Asks for the turns before when the channel is at its top: scrolled
// there, or not yet filling the screen.
function wantEarlier() {
  if (!shown || shown.open !== state.open || !state.earlier) return;
  if (shown.list.scrollTop <= EARLIER_PX) loadEarlier();
}

const messageKey = (m) => m.who + ":" + m.at + ":" + m.text.length;

// markdown-it (assets/phone/markdown-it.min.js, loaded before this file),
// with raw HTML off, so `<img onerror=…>` stays text, and bare http and https
// addresses made links; null where it isn't loaded, which leaves replies as text.
const md = typeof markdownit === "function" ? markdownit({ html: false, linkify: true }) : null;
// Only an address written with its scheme is made a link, never a file name
// such as README.md, which linkify-it would read as a site.
if (md) md.linkify.set({ fuzzyLink: false, fuzzyEmail: false });

// The page's elements for a reply's Markdown, built from markdown-it's
// tokens with `el`, every piece of text a text node: a table in a box, its
// cells wrapping to the screen's width, and a link only for http and https, opening in the
// browser and shown by its text; any other link is its text alone. Its
// `lines` are the lines it shows (a paragraph, a heading, a list item, a
// table row, a line of code), for the fold. A `mermaid` block is drawn as
// a diagram (`diagram`).
function markdown(text) {
  const root = el("div", { class: "body md" });
  root.lines = 0;
  const LINE = ["paragraph_open", "heading_open", "tr_open", "hr", "hardbreak"];
  const stack = [root];
  const top = () => stack[stack.length - 1];
  const opened = (t) => {
    if (t.hidden) return [top(), top()]; // a tight list's paragraph
    if (t.type === "table_open") {
      const table = el("table");
      return [el("div", { class: "table" }, table), table];
    }
    if (t.type === "link_open") {
      const href = t.attrGet("href") || "";
      const node = /^https?:\/\//i.test(href)
        ? el("a", { href, target: "_blank", rel: "noopener noreferrer" })
        : el("span", { class: "link" });
      return [node, node];
    }
    const align = (t.attrGet("style") || "").replace("text-align:", "");
    const node = el(t.tag, { class: align || null, start: t.type === "ordered_list_open" ? t.attrGet("start") : null });
    return [node, node];
  };
  const leaf = (t) => {
    if (t.type === "code_inline") return el("code", {}, t.content);
    if (t.type === "fence" && /^mermaid$/i.test((t.info || "").trim().split(/\s+/)[0])) return diagram(t.content.replace(/\n$/, ""));
    if (t.type === "fence" || t.type === "code_block") return el("pre", {}, el("code", {}, t.content.replace(/\n$/, "")));
    if (t.type === "softbreak") return "\n";
    if (t.type === "hardbreak") return el("br");
    if (t.type === "hr") return el("hr");
    if (t.type === "image") return t.content; // its alt text: no image from elsewhere
    return t.content || null;
  };
  const walk = (tokens) => {
    for (const t of tokens) {
      if (LINE.includes(t.type)) root.lines += 1;
      if (t.type === "fence" || t.type === "code_block") root.lines += t.content.replace(/\n$/, "").split("\n").length;
      if (t.type === "inline") walk(t.children || []);
      else if (t.nesting === 1) {
        const [outer, inner] = opened(t);
        if (outer !== top()) top().append(outer);
        stack.push(inner);
      } else if (t.nesting === -1) stack.pop();
      else {
        const kid = leaf(t);
        if (kid !== null) top().append(kid instanceof Node ? kid : document.createTextNode(kid));
      }
    }
  };
  walk(md.parse(text, {}));
  return root;
}

// A `mermaid` block drawn as a diagram: its source shown as code until
// Mermaid has drawn it, then the picture the width of the view at most,
// opening full screen at a tap; code still, with a line saying so, where
// Mermaid can't read it. Mermaid (assets/phone/mermaid.min.js) is loaded
// only as a page first holds such a block, and draws with its strict
// security level and no HTML labels into an SVG shown as an `<img>` from a
// `blob:` address, so the diagram's own styles stay inside the picture and
// the page's CSP, which allows no inline style, stays as it is. Each source is
// drawn once, kept for the redraws after.
const MERMAID_KEPT = 50; // diagrams kept drawn, the oldest let go past it
const MERMAID_RETRY_MS = 15000; // how long after the script didn't load it is fetched again
const MERMAID_TRIES = 4; // the fetches of the script tried before giving up until the page loads again
const drawn = new Map(); // source → { url } or { failed: true }
const pending = new Map(); // source → the drawing under way, which a redraw meanwhile waits on too
let mermaidLoad = null; // the script loading, then loaded
const mermaidMissed = { at: 0, count: 0 }; // when the script last didn't load, and how many times, for every box alike
let drawing = Promise.resolve(); // one diagram drawn at a time
let diagrams = 0; // for each drawing's own id

function diagram(source) {
  const box = el("div", { class: "diagram" }, el("pre", {}, el("code", {}, source)));
  drawInto(box, source);
  return box;
}

// A script that didn't load leaves the code as it is, with no line saying
// the diagram can't be read, and the box tries again while it is shown.
function drawInto(box, source) {
  const done = drawn.get(source);
  if (done) return showDiagram(box, done);
  if (!pending.has(source)) pending.set(source, drawMermaid(source).finally(() => pending.delete(source)));
  pending.get(source).then((d) => {
    if (!d.unloaded) return betweenTouches(() => showDiagram(box, d));
    if (mermaidMissed.count < MERMAID_TRIES) setTimeout(() => { if (box.isConnected) drawInto(box, source); }, MERMAID_RETRY_MS);
  });
}

// A list at its end when the picture arrives stays there once it has its
// size, which the code shown before it didn't share.
// One above what is being read grows without moving it, as turns loaded
// above don't.
function showDiagram(box, d) {
  const list = box.closest ? box.closest(".channel, .turn, .panel-list") : null;
  // The channel and the sheet keep to their newest message; a tab's view is read from its top.
  const followsEnd = list && !list.classList.contains("panel-list");
  const atEnd = followsEnd && list.scrollTop + list.clientHeight >= list.scrollHeight - 40;
  // Its height changing by `change`, the list kept at its end, or on what
  // it shows when the box starts above the list's top.
  const keep = (change) => {
    if (!list) return change();
    const above = box.getBoundingClientRect().top < list.getBoundingClientRect().top;
    const before = box.offsetHeight;
    change();
    if (atEnd) list.scrollTop = list.scrollHeight;
    else if (above) list.scrollTop += box.offsetHeight - before;
  };
  if (d.failed) {
    if (!box.querySelector(".diagram-failed")) keep(() => box.append(el("div", { class: "diagram-failed" }, "The diagram couldn't be drawn.")));
    return;
  }
  let shownHeight = 0;
  let shownTop = 0;
  const img = el("img", {
    src: d.url,
    alt: "A diagram",
    onload: () => {
      if (!list) return;
      betweenTouches(() => {
        const above = box.getBoundingClientRect().top < list.getBoundingClientRect().top;
        const scrolledUp = list.scrollTop < shownTop;
        if (atEnd && !scrolledUp) list.scrollTop = list.scrollHeight;
        else if (above) list.scrollTop += box.offsetHeight - shownHeight;
      });
    },
  });
  keep(() => box.replaceChildren(
    el(
      "button",
      {
        class: "diagram-shot",
        "aria-label": "Show the diagram whole",
        // In a turn that is itself the button (the tab's sheet), a tap does
        // what a tap on the rest of the turn does.
        onclick: (e) => {
          if (e.currentTarget.parentNode.closest('[role="button"]')) return;
          wholeDiagram(d.url);
        },
      },
      img,
    ),
  ));
  shownHeight = box.offsetHeight;
  if (list) shownTop = list.scrollTop;
}

// The app's colors, as a dark theme of Mermaid's.
const MERMAID_FONT = '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, monospace';
const MERMAID_THEME = {
  darkMode: true,
  background: "#11121a",
  fontFamily: MERMAID_FONT,
  fontSize: "16px",
  primaryColor: "#20243a",
  primaryTextColor: "#c9cdd9",
  primaryBorderColor: "#5fd7ff",
  secondaryColor: "#262b40",
  secondaryTextColor: "#c9cdd9",
  secondaryBorderColor: "#3a3f52",
  tertiaryColor: "#1b1e29",
  tertiaryTextColor: "#c9cdd9",
  tertiaryBorderColor: "#3a3f52",
  lineColor: "#8d93a8",
  textColor: "#c9cdd9",
  mainBkg: "#20243a",
  nodeBorder: "#5fd7ff",
  clusterBkg: "#1b1e29",
  clusterBorder: "#3a3f52",
  edgeLabelBackground: "#1b1e29",
  noteBkgColor: "#3a3220",
  noteTextColor: "#f2c56b",
  noteBorderColor: "#f2c56b",
  actorBkg: "#20243a",
  actorBorder: "#5fd7ff",
  actorTextColor: "#c9cdd9",
  signalColor: "#c9cdd9",
  signalTextColor: "#c9cdd9",
  labelBoxBkgColor: "#20243a",
  labelTextColor: "#c9cdd9",
};

function loadMermaid() {
  const missedLately = mermaidMissed.count >= MERMAID_TRIES || Date.now() - mermaidMissed.at < MERMAID_RETRY_MS;
  if (!mermaidLoad && missedLately) return Promise.reject(new Error("Mermaid didn't load"));
  if (!mermaidLoad) {
    mermaidLoad = new Promise((resolve, reject) => {
      const script = el("script", {
        src: "/mermaid.min.js",
        onload: () => {
          const mermaid = globalThis.mermaid;
          if (!mermaid) return reject(new Error("Mermaid didn't load"));
          mermaid.initialize({
            startOnLoad: false,
            securityLevel: "strict",
            htmlLabels: false,
            flowchart: { htmlLabels: false },
            suppressErrorRendering: true,
            theme: "base",
            darkMode: true,
            fontFamily: MERMAID_FONT,
            themeVariables: MERMAID_THEME,
          });
          resolve(mermaid);
        },
        onerror: () => {
          script.remove();
          reject(new Error("Mermaid didn't load"));
        },
      });
      document.head.append(script);
    });
    // Tried again by the next try, the computer perhaps reached by then.
    const loading = mermaidLoad;
    loading.catch(() => {
      if (mermaidLoad === loading) mermaidLoad = null;
      mermaidMissed.at = Date.now();
      mermaidMissed.count += 1;
    });
  }
  return mermaidLoad;
}

// The SVG Mermaid drew, as XML, sized by its viewBox, since one sized
// "100%" has no size of its own as an image. Mermaid writes it as HTML,
// where an entity such as `&nbsp;` in a label is no XML, so it is read as
// HTML and written out as XML.
function sized(svg) {
  const root = new DOMParser().parseFromString(svg, "text/html").body.querySelector("svg");
  if (!root) throw new Error("Mermaid drew no SVG");
  const box = (root.getAttribute("viewBox") || "").split(/[\s,]+/).map(Number);
  if (box.length === 4 && box[2] > 0 && box[3] > 0) {
    root.setAttribute("width", String(Math.ceil(box[2])));
    root.setAttribute("height", String(Math.ceil(box[3])));
    root.style.removeProperty("max-width");
  }
  return new XMLSerializer().serializeToString(root);
}

// The diagram drawn, or failed; a script that didn't load is `unloaded`,
// not kept, so the next try loads it again.
function drawMermaid(source) {
  const job = drawing.then(async () => {
    const mermaid = await loadMermaid();
    // Measured in a holder of its own, styled as the diagram is, since the
    // CSP keeps Mermaid's own styles off the page.
    const holder = el("div", { class: "diagram-measure", "aria-hidden": "true" });
    document.body.append(holder);
    try {
      const { svg } = await mermaid.render("mermaid-" + ++diagrams, source, holder);
      return { url: URL.createObjectURL(new Blob([sized(svg)], { type: "image/svg+xml" })) };
    } catch (_) {
      return { failed: true };
    } finally {
      holder.remove();
    }
  });
  drawing = job.catch(() => {});
  return job.then(
    (d) => {
      const was = drawn.get(source);
      if (was && was.url && was.url !== d.url) URL.revokeObjectURL(was.url);
      drawn.set(source, d);
      while (drawn.size > MERMAID_KEPT) {
        const [oldest, kept] = drawn.entries().next().value;
        if (kept.url) URL.revokeObjectURL(kept.url);
        drawn.delete(oldest);
      }
      return d;
    },
    () => ({ unloaded: true }),
  );
}

// A diagram shown whole over everything, the channel or a tab's view, as
// an image is, until its × or a tap at its fitted size.
let wholeShown = null; // the diagram shown whole, put away as another tab opens
function wholeDiagram(url) {
  const box = zoomable(el("img", { src: url, alt: "The diagram, whole", draggable: "false" }), () => box.remove(), () => box.isConnected);
  box.classList.add("diagram-whole");
  document.body.append(box);
  wholeShown = box;
}

// The messages as the channel draws them: each turn (what you said, or
// another tab's Claude sent, and what followed it) with everything Claude did before its final reply (its
// tool calls and the text it wrote between them) folded into one `steps`
// row, the reply after its last tool call left open. The newest turn of a
// working tab has no final reply yet, so all of it folds, and its row shows
// the latest step. A turn with no tool calls has no row; one opened shows
// its steps after the row. A turn ended by `switchboard respawn` keeps the
// text before that call open as its reply, after the row.
// What starts a turn: what you said, or what another tab's Claude sent,
// both shown; Claude Code's wake-up for a finished background task
// (`task`), shown as a dim line; or a subagent's report back (`turn`),
// which starts one but isn't drawn.
const starts = (m) => m.who === "you" || m.who === "tab" || m.who === "task" || m.who === "turn";
// A turn that ends by running `switchboard respawn` (queue-and-clean's
// last step) ends its session there, so the text written just before that
// call is the turn's reply.
const respawns = (m) => m.who === "tool" && /^Bash: (.*\s)?switchboard respawn\b/.test(m.text);

function turns(messages, working) {
  const groups = [];
  // Another tab's message that came in while Claude worked (`queued`) was
  // queued into the running turn, as the relay reads it, so it sits among
  // that turn's steps rather than starting one.
  for (const m of messages) {
    if ((starts(m) && !m.queued) || !groups.length) groups.push([]);
    groups[groups.length - 1].push(m);
  }
  // Each turn's key is what you said, which stays put as Claude adds steps.
  // The first group may start mid-turn, where the computer stopped reading
  // back before finding what started it: it
  // keeps the key its turn had when last drawn, the newest of those keys no
  // turn drawn now has (older turns have left the window whole), since its
  // first step moves as the window does. A message you just sent (`sent`)
  // is the phone's copy until the computer's replaces it, so its key is
  // never carried.
  const keys = groups.map((turn) => (!starts(turn[0]) ? "" : (turn[0].sent ? "sent:" : "steps:") + messageKey(turn[0])));
  if (groups.length && !keys[0]) {
    const gone = state.turnKeys.filter((k) => k.startsWith("steps:") && !keys.includes(k));
    keys[0] = gone.length ? gone[gone.length - 1] : "steps:" + messageKey(groups[0][0]);
  }
  state.turnKeys = keys;
  return groups.flatMap((turn, g) => {
    const opened = starts(turn[0]) ? 1 : 0;
    const said = opened && turn[0].who !== "turn" ? [turn[0]] : [];
    const rest = turn.slice(opened);
    const last = rest.map((m) => m.who).lastIndexOf("tool");
    if (last < 0) return [...said, ...rest];
    // A landing that retried its respawn ends with several in a row: the
    // reply is the text before the first of them.
    let ended = last;
    while (ended > 0 && respawns(rest[ended]) && respawns(rest[ended - 1])) ended -= 1;
    let replied = ended;
    while (respawns(rest[ended]) && replied > 0 && rest[replied - 1].who === "claude") replied -= 1;
    const reply = rest.slice(replied, ended);
    // An API error after the last step ended the turn, though the tab may still read working.
    const stopped = rest.slice(last + 1).some((m) => m.who === "error");
    const unanswered = !reply.length && !stopped && working && g === groups.length - 1;
    const steps = unanswered ? rest : [...rest.slice(0, replied), ...rest.slice(ended, last + 1)];
    // The pictures Claude showed stay in sight with the steps folded.
    const looks = steps.filter((m) => m.who === "look");
    const key = keys[g];
    const open = state.unfolded.has(key);
    const row = {
      who: "steps",
      key,
      open,
      count: steps.filter((m) => m.who === "tool").length,
      latest: unanswered ? steps[steps.length - 1].text : "",
    };
    return [...said, row, ...(open ? steps : looks), ...reply, ...(unanswered ? [] : rest.slice(last + 1))];
  });
}

// A turn's steps folded into one row, a button that opens them and folds
// them again, kept with the open tab's messages opened (`state.unfolded`).
function stepsRow(m) {
  const words = (m.open ? "▾ " : "▸ ") + m.count + (m.count === 1 ? " step" : " steps");
  const node = el(
    "button",
    {
      class: "steps",
      "aria-expanded": String(m.open),
      onclick: () => {
        if (m.open) state.unfolded.delete(m.key);
        else state.unfolded.add(m.key);
        if (shown) shown.drawn = null;
        render();
        const again = shown && Array.from(shown.messages.querySelectorAll("button.steps")).find((b) => b.key === m.key);
        if (again) again.focus();
      },
    },
    words,
    m.latest ? el("span", { class: "latest" }, " · " + m.latest.split("\n")[0]) : null,
  );
  node.key = m.key;
  return el("div", { class: "msg" }, el("span"), node);
}

function message(m, i, all) {
  if (m.who === "steps") return stepsRow(m);
  if (m.who === "tool") return el("div", { class: "msg" }, el("span"), el("div", { class: "tool" }, m.text));
  if (m.who === "task") return el("div", { class: "msg" }, el("span"), el("div", { class: "task" }, m.text));
  // The API error a turn stopped on, as Claude Code wrote it, apart from Claude's words.
  if (m.who === "error") return el("div", { class: "msg" }, el("span"), el("div", { class: "error" }, m.text));
  const prev = all[i - 1];
  // One header over messages in a row only from the same sender: two
  // tabs' messages in a row each keep theirs (board 182). A look is
  // Claude's showing pictures: Claude's, as its words are.
  const speaker = (x) => (x.who === "look" ? "claude" : x.who);
  const same = prev && prev.who !== "tool" && prev.who !== "steps" && speaker(prev) === speaker(m) && (m.who !== "tab" || prev.from === m.from);
  const who = m.who === "you" ? "You" : m.who === "tab" ? m.from || "Another tab" : "Claude";
  const name = m.who === "tab" && m.tab
    ? el("span", { class: "who" }, el("span", { class: "num " + hue({ index: m.tab }) }, String(m.tab)), who.slice(String(m.tab).length))
    : el("span", { class: "who" }, who);
  const initial = m.who === "tab" ? (m.tab ? String(m.tab) : "↪") : who[0];
  const when = el("span", { class: "when" }, ago(m.at));
  when.at = m.at;
  const key = messageKey(m);
  const body = !m.text ? null : m.who !== "you" && md ? markdown(m.text) : el("div", { class: "body" }, m.text);
  // Rendered, a link's address, the Markdown's marks and the blank lines
  // between its blocks aren't counted.
  const shown = body ? body.textContent : "";
  const lines = body && body.lines !== undefined ? body.lines : m.text.split("\n").length;
  const long = lines > 10 || shown.length > 700;
  const folded = long && !state.unfolded.has(key);
  if (folded) body.classList.add("folded");
  const images = (m.images || []).length
    ? el(
        "div",
        { class: "shots" },
        m.images.map((name, n) => {
          const title = (m.titles || [])[n];
          const shot = el(
            "button",
            { class: "shot", "aria-label": "Show " + (title ? title : "the image") + " whole", onclick: () => { state.full = name; render(); } },
            el("img", { src: pictureAt(name), alt: m.who === "you" ? "An image you sent" : "A picture Claude showed", loading: "lazy" }),
          );
          return title ? el("figure", { class: "titled" }, shot, el("figcaption", {}, title)) : shot;
        }),
      )
    : null;
  // Show all opens a long message whole, and Show less, in its place, folds
  // it back, the message's top kept in view.
  const more = long
    ? el("button", {
        class: "more",
        onclick: () => {
          const opening = !state.unfolded.has(key);
          if (opening) state.unfolded.add(key);
          else state.unfolded.delete(key);
          body.classList.toggle("folded", !opening);
          more.textContent = opening ? "Show less" : "Show all";
          const node = !opening && more.closest && more.closest(".msg");
          // Its top hidden above the channel (under the header, not only off the screen).
          const list = node && node.closest(".channel");
          const listTop = list ? list.getBoundingClientRect().top : 0;
          if (node && node.getBoundingClientRect().top < listTop) node.scrollIntoView({ block: "start" });
        },
      }, folded ? "Show all" : "Show less")
    : null;
  return el(
    "div",
    { class: "msg" },
    same ? el("span") : el("span", { class: "avatar " + speaker(m) }, initial),
    same ? null : el("div", {}, name, when),
    body,
    more,
    images,
  );
}

// An image shown whole, over the channel, until its × or a tap while it is
// at its fitted size. It zooms and pans, as a tab's screen does (`pinchable`):
// two fingers pinch it about the point between them (a trackpad's pinch in
// Chrome, a wheel with Ctrl, in the preview), one finger (or the mouse) drags it while
// zoomed, and a double tap zooms to 2.5× there or back to fitted. The zoom is
// a transform alone, so the page never reflows, and the image's edges are
// held at the screen's once it is bigger than the screen.
const ZOOM_MOST = 5;
const ZOOM_TAPPED = 2.5;
const DOUBLE_TAP = 300; // ms between a double tap's taps
const TAP_SLOP = 10; // px a tap may move and still be a tap

function full() {
  if (!state.full) return null;
  const name = state.full;
  const closed = () => {
    state.full = null;
    render();
  };
  return zoomable(el("img", { src: pictureAt(name), alt: "The image, whole", draggable: "false" }), closed, () => state.full === name);
}

// The box an image (or a diagram) is shown whole in, from its element, with
// what closes it and whether it is still the one shown.
function zoomable(img, closed, showing) {
  const close = () => {
    if (tapped) clearTimeout(tapped.timer);
    closed();
  };
  const box = el(
    "div",
    { class: "full" },
    el("button", { class: "icon close", "aria-label": "Close", onclick: close }, "×"),
    img,
  );
  // The image's place at its fitted size, read whenever it is there.
  let base = null; // { left, top, width, height }
  let s = 1;
  let tx = 0;
  let ty = 0;
  const fitted = () => s === 1;
  const measure = () => {
    if (!fitted() || !img.getBoundingClientRect) return;
    const r = img.getBoundingClientRect();
    // Not yet loaded, it has no size to zoom about.
    if (!r.width || !r.height) return;
    base = { left: r.left, top: r.top, width: r.width, height: r.height };
  };
  // Where an edge of the image sits on one axis: held to the screen's edges
  // while bigger than it, else centered where it was fitted, moving toward the
  // screen's middle as it grows so nothing jumps as it fills the screen.
  const edge = (wanted, start, size, screen) => {
    const now = size * s;
    if (now >= screen) return Math.min(0, Math.max(screen - now, wanted));
    const off = start - (screen - size) / 2;
    return (screen - now) / 2 + (screen > size ? (off * (screen - now)) / (screen - size) : 0);
  };
  const draw = () => {
    img.style.transform = fitted() ? "" : `translate(${tx}px, ${ty}px) scale(${s})`;
  };
  // Zoom to `to` keeping the image's point under (x, y) at (x2, y2).
  const zoom = (to, x, y, x2 = x, y2 = y) => {
    if (!base) return;
    const u = (x - base.left - tx) / s;
    const v = (y - base.top - ty) / s;
    s = Math.min(ZOOM_MOST, Math.max(1, to));
    if (s < 1.001) s = 1;
    pan(x2 - base.left - u * s, y2 - base.top - v * s);
  };
  const pan = (x, y) => {
    tx = edge(base.left + x, base.left, base.width, window.innerWidth) - base.left;
    ty = edge(base.top + y, base.top, base.height, window.innerHeight) - base.top;
    if (fitted()) tx = ty = 0;
    draw();
  };
  const settle = (on) => img.classList.toggle("settle", on);

  // The pointers down, by id, and the gesture they started.
  const down = new Map();
  let gesture = null; // { s, tx, ty, x, y, apart } as it started
  let moved = false;
  let tapped = null; // { x, y, at, timer }: a tap that may become a double tap
  const begin = () => {
    measure();
    const [a, b] = [...down.values()];
    gesture = b
      ? { s, tx, ty, x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, apart: Math.hypot(a.x - b.x, a.y - b.y) || 1 }
      : { s, tx, ty, x: a.x, y: a.y };
  };
  box.addEventListener("pointerdown", (e) => {
    if (e.target.closest("button")) return;
    if (!down.size) moved = false;
    // A finger down again starts a gesture, never the tap before it closing.
    if (tapped && down.size) {
      clearTimeout(tapped.timer);
      tapped = null;
    }
    settle(false);
    down.set(e.pointerId, { x: e.clientX, y: e.clientY, x0: e.clientX, y0: e.clientY });
    if (box.setPointerCapture) box.setPointerCapture(e.pointerId);
    begin();
  });
  box.addEventListener("pointermove", (e) => {
    const p = down.get(e.pointerId);
    if (!p || !gesture || !base) return;
    p.x = e.clientX;
    p.y = e.clientY;
    if (Math.hypot(p.x - p.x0, p.y - p.y0) > TAP_SLOP) moved = true;
    const [a, b] = [...down.values()];
    if (b) {
      const x = (a.x + b.x) / 2;
      const y = (a.y + b.y) / 2;
      const to = (gesture.s * Math.hypot(a.x - b.x, a.y - b.y)) / gesture.apart;
      // From the gesture's start, so the fingers' point stays under them.
      [s, tx, ty] = [gesture.s, gesture.tx, gesture.ty];
      zoom(to, gesture.x, gesture.y, x, y);
    } else if (!fitted()) {
      pan(gesture.tx + p.x - gesture.x, gesture.ty + p.y - gesture.y);
    }
  });
  const up = (e) => {
    if (!down.delete(e.pointerId)) return;
    if (down.size) begin();
    else gesture = null;
  };
  box.addEventListener("pointerup", up);
  box.addEventListener("pointercancel", up);

  // A trackpad's pinch reaches a desktop browser as a wheel with Ctrl.
  box.addEventListener("wheel", (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    // Without the double tap's easing first, so the image is measured where it ends.
    settle(false);
    measure();
    zoom(s * Math.exp(-e.deltaY / 100), e.clientX, e.clientY);
  }, { passive: false });

  // A tap closes it while fitted, once it is plainly not a double tap.
  box.addEventListener("click", (e) => {
    if (e.target.closest("button") || moved) return;
    const at = e.timeStamp;
    if (tapped && at - tapped.at < DOUBLE_TAP && Math.hypot(e.clientX - tapped.x, e.clientY - tapped.y) < 40) {
      clearTimeout(tapped.timer);
      tapped = null;
      measure();
      settle(true);
      if (fitted()) zoom(ZOOM_TAPPED, e.clientX, e.clientY);
      else zoom(1, e.clientX, e.clientY);
      return;
    }
    if (tapped) clearTimeout(tapped.timer);
    tapped = { x: e.clientX, y: e.clientY, at, timer: setTimeout(() => {
      tapped = null;
      if (fitted() && showing()) close();
    }, DOUBLE_TAP) };
  });
  return box;
}

// One chosen image kept on the computer for the tab; its name.
async function upload(n, file) {
  const res = await fetch("/api/tabs/" + n + "/image", {
    method: "POST",
    headers: { "Content-Type": file.type || "application/octet-stream", ...buildHeader() },
    body: file,
    credentials: "same-origin",
  });
  if (res.status === 403) {
    await start();
    throw new Error("refused");
  }
  if (res.status === 413) throw new Error("an image can't be over 20 MB");
  let data = null;
  try {
    data = await res.json();
  } catch (_) {
    data = null;
  }
  if (!res.ok) throw new Error((data && data.error) || res.statusText);
  return data.id;
}

function card(tab) {
  const p = tab.prompt;
  if (!p) {
    if (tab.unread && state.screen) {
      return el(
        "div",
        { class: "card" },
        el("div", { class: "top" }, el("span", {}, "● Waiting on you")),
        el("div", { class: "question" }, "Claude shows something the phone can't read here"),
        screenButton(tab),
      );
    }
    if (state.answered) return el("div", { class: "card" }, el("div", { class: "answered" }, state.answered));
    return null;
  }
  const options = p.options.filter((o) => o.n !== p.free);
  const waiting = !!state.sent && state.sent.pane === tab.pane && state.sent.key === promptKey(p);
  const steps = p.steps && p.steps.length ? p.steps : null;
  const shown = steps && p.shown !== null && p.shown !== undefined ? steps[p.shown] : null;
  const questions = steps ? steps.filter((s) => !s.submit).length : 0;
  const place = !shown ? null : shown.submit ? "review" : p.shown + 1 + " of " + questions;
  const review = shown && shown.submit ? reviewed(p, waiting) : null;
  const c = el(
    "div",
    { class: "card" },
    el(
      "div",
      { class: "top" },
      el("span", {}, "● Waiting on you"),
      p.multi ? el("span", { class: "chip y" }, "choose several") : null,
      place ? el("span", {}, place) : null,
    ),
    steps ? stepsLine(p, waiting) : null,
    review || [
      el("div", { class: "question" }, p.question || "Claude asks"),
      ...options.map((o, i) => choice(p, o, i, waiting)),
      p.multi ? el("button", { class: "option lit", onclick: () => answer("submit", p), disabled: waiting }, "Submit") : null,
    ],
    state.error ? el("div", { class: "error" }, state.error, screenButton(tab)) : null,
  );
  return c;
}

// The steps of a prompt of several questions (board 188), at the card's
// head: ‹ and › step back and forward, as ← and → do at the computer, dimmed
// at the first and last step; between them each question's name, the one
// shown lit and each answered one with ✓, Submit last, a tap on one stepping
// straight to it. A swipe across the card stays the channel's.
function stepsLine(p, waiting) {
  const at = p.shown;
  const last = p.steps.length - 1;
  return el(
    "div",
    { class: "steps" },
    el("button", { class: "icon", "aria-label": "The question before", disabled: waiting || at === 0, onclick: () => step("back", p) }, "‹"),
    el(
      "div",
      { class: "names" },
      p.steps.map((s, i) =>
        el(
          "button",
          {
            class: "name" + (i === at ? " lit" : "") + (s.answered ? " answered" : ""),
            "aria-current": i === at ? "step" : null,
            disabled: waiting,
            onclick: () => {
              if (i !== at) step(s.name, p);
            },
          },
          (s.answered ? "✓ " : "") + s.name,
        ),
      ),
    ),
    el("button", { class: "icon", "aria-label": "The question after", disabled: waiting || at === last, onclick: () => step("forward", p) }, "›"),
  );
}

// Submit's step: each answer under its question's name, "Not answered"
// for one left unanswered, a tap on one stepping back to it, then Cancel at the left and Submit answers lit at the
// right, as Claude Code's review offers them. `null` when the review can't be
// matched to its options, so the card shows them as it shows any.
function reviewed(p, waiting) {
  const submit = p.options.find((o) => o.label === "Submit answers");
  const cancel = p.options.find((o) => o.label === "Cancel");
  if (!submit || !cancel) return null;
  return [
    el("div", { class: "question" }, "Review your answers"),
    ...p.review.map((r) => {
      const s = r.step === null || r.step === undefined ? null : p.steps[r.step];
      return el(
        "button",
        { class: "reviewed", disabled: waiting || !s, onclick: () => s && step(s.name, p) },
        el("span", { class: "q" }, s ? s.name : r.question),
        el("span", { class: "a" + (r.answer == null ? " none" : "") }, r.answer == null ? "Not answered" : "→ " + r.answer),
        s ? el("span", { class: "go" }, "›") : null,
      );
    }),
    el(
      "div",
      { class: "pair" },
      el("button", { class: "option", onclick: () => answer(String(cancel.n), p), disabled: waiting }, "Cancel"),
      el("button", { class: "option lit", onclick: () => answer(String(submit.n), p), disabled: waiting }, "Submit answers"),
    ),
  ];
}

// One choice: its button, which answers, and, when the question explains
// it, an info button beside it that shows the explainer under it and hides
// it again, answering nothing.
function choice(p, o, i, waiting) {
  // Among a prompt's steps the cursor's option is lit, which on a step
  // already answered is the answer given, and so it is in an MCP server's
  // input prompt, the one with a cursor and no free option; elsewhere the
  // first is.
  const stepped = !!(p.steps && p.steps.length) && typeof p.cursor === "number";
  const arrowed = !stepped && p.free == null && typeof p.cursor === "number";
  const lit = !p.multi && (stepped || arrowed ? o.n === p.cursor : i === 0);
  const given = stepped && lit && p.shown !== null && p.shown !== undefined && p.steps[p.shown].answered;
  const button = el(
    "button",
    {
      class: "option" + (lit ? " lit" : "") + (o.checked ? " ticked" : ""),
      onclick: () => answer(String(o.n), p),
      disabled: waiting,
    },
    el("span", { class: "n" }, o.n + "."),
    o.label,
    given ? el("span", { class: "given" }, " ✓") : null,
  );
  if (!o.detail) return button;
  const key = p.id + ":" + o.n;
  const open = state.explained === key;
  const going = !open && underWay("explain:" + key);
  const explainer = open || going ? resume(el("div", { class: "explainer" }, o.detail), "explain:" + key) : null;
  const info = el(
    "button",
    {
      class: "icon info" + (open ? " lit" : ""),
      "aria-label": open ? "Hide what this choice means" : "Show what this choice means",
      "aria-expanded": String(open),
      onclick: () => {
        state.explained = open ? "" : key;
        play("explain:" + key, open ? "going" : "coming", ms("--quick"));
        render();
        // Closing, it is drawn going until its slide ends, then left out.
        if (open && moves) setTimeout(render, ms("--quick"));
      },
    },
    "i",
  );
  return el("div", { class: "choice" }, el("div", { class: "row" }, button, info), explainer);
}

// A prompt as it stands: its id and which options are ticked, so a tick
// that changes nothing else still lets the next tap through.
const promptKey = (p) => p.id + ":" + p.options.map((o) => (o.checked ? 1 : 0)).join("");

// The prompt's buttons wait once tapped for the prompt to change; one still
// showing after a while (the same question asked again, or a press Claude
// didn't take) takes a tap again.
const SENT_MS = 8000;
function waitOn(pane, p) {
  const sent = (state.sent = { pane, key: promptKey(p) });
  setTimeout(() => {
    if (state.sent !== sent) return;
    state.sent = null;
    betweenTouches(render);
  }, SENT_MS);
}

// Each button answers the prompt it was drawn for (`p`), whichever has taken
// its place since, so the computer refuses a tap on one no longer showing;
// the composer's words answer the one showing.
const answer = (reply, p) => whileSending(() => answerNow({ choice: [reply] }, p));
const answerTyped = (text, p) => whileSending(() => answerNow(typedAnswer(text, p), p));

// Your own answer, unless what you typed is one of the choices: its number
// or the start of its words, or, where several may be ticked, their numbers
// or a word for Submit.
function typedAnswer(text, p) {
  const chosen = (typed) => {
    const isNumber = /^\d{1,2}$/.test(typed);
    const starts = (o) => typed.length > 1 && o.label.toLowerCase().startsWith(typed.toLowerCase());
    return p.options.find((o) => o.n !== p.free && (isNumber ? o.n === Number(typed) : starts(o)));
  };
  if (p.multi && /^(submit|done|next)$/i.test(text)) return { choice: ["submit"] };
  if (p.multi && /^\d{1,2}([\s,]+\d{1,2})+$/.test(text)) {
    const all = [...new Set(text.split(/[\s,]+/))].map(chosen);
    if (all.every(Boolean)) return { choice: all.map((o) => String(o.n)) };
  }
  const one = chosen(text);
  return one ? { choice: [String(one.n)] } : { words: [text] };
}

const onPrompt = (p) => ({ type: "prompt", prompt: p.id });

// A step over a prompt's questions: `back`, `forward` or a step's name,
// pressed as ← or → at the computer. Its buttons wait for the step to change.
const step = (to, p) => whileSending(() => stepNow(to, p));

async function stepNow(to, p) {
  state.error = "";
  const tab = current();
  if (!tab || !tab.prompt) return;
  waitOn(tab.pane, p);
  render();
  try {
    await runAction("step", onPrompt(p), { step: [to] });
  } catch (e) {
    state.error = String(e.message || e);
    state.sent = null;
  }
  betweenTouches(render);
}

async function answerNow(given, drawn) {
  state.error = "";
  const tab = current();
  if (!tab || !tab.prompt) return;
  const p = drawn || tab.prompt;
  // Ticking an option of a question that takes several answers buzzes nothing; its Submit does.
  const isTick = p.multi && !!given.choice && given.choice[0] !== "submit";
  if (!isTick) buzz();
  // One answer for the prompt shown: its buttons wait for the next one.
  waitOn(tab.pane, p);
  render();
  try {
    const done = await runAction("answer", onPrompt(p), given);
    const said = done.say || (given.words ? "Answered \"" + given.words[0] + "\"" : "Answered");
    state.answered = said + " · from your phone";
  } catch (e) {
    state.error = String(e.message || e);
    state.sent = null;
  }
  betweenTouches(render);
}

// The composer, made as a tab opens and kept until another does, so its
// field keeps its focus, what is typed and the cursor through the redraws;
// `sync` follows the prompt the tab waits on, the images chosen and the error.
function composer() {
  // Message text, not a form's field: no name AutoFill could fill with a
  // contact or address, with the keyboard's suggestions and corrections kept.
  const field = el("textarea", {
    rows: 1,
    name: "message",
    autocomplete: "off",
    autocorrect: "on",
    autocapitalize: "sentences",
    spellcheck: "true",
  });
  const send = el("button", { class: "icon send", "aria-label": "Send" }, "➤");
  // The photo library alone: images, several at once, no camera.
  const kinds = ["image/png", "image/jpeg", "image/gif", "image/webp"];
  const picker = el("input", { type: "file", accept: kinds.join(","), multiple: true, hidden: true });
  picker.addEventListener("change", () => {
    for (const file of picker.files) state.chosen.push({ file, url: URL.createObjectURL(file) });
    picker.value = "";
    render();
  });
  const plus = el("button", { class: "icon plus", "aria-label": "Add images from your photos", onclick: () => picker.click() }, "+");
  const free = () => {
    const tab = current();
    return !!(tab && tab.prompt && tab.prompt.free);
  };
  const ready = () => field.value.trim() !== "" || (!free() && state.chosen.length > 0);
  // While the tab's Claude works and Esc would stop it (the computer's
  // `stoppable`: nothing asked, no dialog, its view not scrolled back), an
  // empty composer's button is Stop (■), and Send again once there is
  // something to send, which queues it.
  const stopping = () => {
    const tab = current();
    return !!(tab && tab.stoppable && !tab.prompt && !ready());
  };
  const light = () => {
    const stop = stopping();
    send.textContent = stop ? "■" : "➤";
    send.setAttribute("aria-label", stop ? "Stop" : "Send");
    send.classList.toggle("stop", stop);
    send.classList.toggle("lit", !stop && ready());
  };
  // CSS grows the box with its text (`field-sizing: content`). Where that
  // isn't supported it is measured here, which forces a layout of the whole
  // page, its channel included, so only when the text's line count could
  // have changed: a newline more or fewer, or a line's length crossing a
  // quarter of the characters the box fits across, so a wrap waits at most
  // a few characters for the box to grow. The width is read only as the box
  // is measured.
  const sizedByCss = !!globalThis.CSS?.supports("field-sizing", "content");
  let measured = { key: null, step: 1 };
  const keyOf = (step) => field.value.split("\n").map((line) => Math.floor(line.length / step)).join();
  const fit = () => {
    if (sizedByCss || keyOf(measured.step) === measured.key) return;
    field.style.height = "auto";
    field.style.height = field.scrollHeight + "px";
    // About half an em a character, less the box's padding.
    const perLine = Math.floor((field.clientWidth - 28) / 8);
    const step = Math.max(1, Math.floor(perLine / 4)) || 1;
    measured = { key: keyOf(step), step };
  };
  const resize = () => {
    light();
    fit();
  };
  field.addEventListener("input", resize);
  // A draft cleared lets a held update reload.
  field.addEventListener("input", reloadIfFree);
  // Images pasted join the ones + chose; the clipboard's text, if any, still
  // pastes as the browser would. A prompt's own answer takes no images.
  field.addEventListener("paste", (e) => {
    if (free()) return;
    const files = [...(e.clipboardData?.items || [])]
      .filter((item) => item.kind === "file" && kinds.includes(item.type))
      .map((item) => item.getAsFile())
      .filter(Boolean);
    if (!files.length) return;
    for (const file of files) state.chosen.push({ file, url: URL.createObjectURL(file) });
    render();
  });
  send.addEventListener("click", async () => {
    const text = field.value.trim();
    if (stopping()) return askStop(state.open);
    if (!ready()) return;
    await whileSending(() => sendNow(text));
  });
  const sendNow = async (text) => {
    const answering = free();
    send.disabled = true;
    state.error = "";
    // Taken out of the composer as it is sent, so a second tap can't send
    // it again; given back if it fails.
    const chosen = answering ? [] : state.chosen;
    field.value = "";
    resize();
    if (!answering) state.chosen = [];
    const n = state.open;
    const places = state.messages.map((m) => (m.offset === undefined ? -1 : m.offset));
    const after = Math.max(-1, ...places);
    state.maybeSent = null;
    try {
      if (answering) await answerTyped(text, current().prompt);
      else {
        buzz();
        const images = [];
        for (const c of chosen) images.push(await upload(n, c.file));
        const given = { ...(text ? { words: [text] } : {}), ...(images.length ? { pictures: images } : {}) };
        await runAction("message", onPane(n), given);
        for (const c of chosen) URL.revokeObjectURL(c.url);
        // Only while its channel is still the one open.
        if (state.open === n) {
          state.messages.push({ who: "you", text, images, at: Date.now(), sent: true, after });
        }
        betweenTouches(renderAtEnd);
      }
    } catch (e) {
      state.error = String(e.message || e);
      field.value = text;
      resize();
      if (state.open === n) {
        state.chosen = chosen.concat(state.chosen);
        // Given back all the same, until the channel shows that it went.
        if (e.unsure && !answering) state.maybeSent = { text, after, chosen };
        takeMaybeSent();
      }
      betweenTouches(render);
    } finally {
      send.disabled = false;
    }
  };
  let tray = el("div");
  let trayShown = new Set();
  let error = el("div");
  const box = el("div", { class: "composing" }, tray, error, el("div", { class: "composer" }, plus, picker, field, send));
  // What was given back had gone after all: taken out, unless edited since.
  box.went = ({ text, chosen }) => {
    if (field.value.trim() !== text.trim()) return;
    field.value = "";
    for (const c of chosen) if (state.chosen.includes(c)) drop(state.chosen.indexOf(c));
    resize();
  };
  box.sync = (tab) => {
    const p = tab.prompt;
    const free = p && p.free;
    field.placeholder = p && !free ? "Answer the question above" : free ? "Your own answer" : "Message " + tab.index + " " + tab.name;
    field.disabled = !!(p && !free);
    plus.disabled = !!p;
    // A thumbnail added grows in, and one dropped shrinks away before it goes.
    const newTray = state.chosen.length
      ? el(
          "div",
          { class: "tray" },
          state.chosen.map((c) => {
            if (!trayShown.has(c.url)) play("shot:" + c.url, "coming", ms("--quick"));
            const gone = () => {
              const i = state.chosen.indexOf(c);
              if (i >= 0) drop(i);
              render();
            };
            const shot = el(
              "div",
              { class: "shot" },
              el("img", { src: c.url, alt: "An image to send" }),
              el("button", {
                class: "drop",
                "aria-label": "Drop this image",
                onclick: () => {
                  if (!moves) return gone();
                  play("shot:" + c.url, "going", ms("--quick"));
                  render();
                  setTimeout(gone, ms("--quick"));
                },
              }),
            );
            resume(shot, "shot:" + c.url);
            return shot;
          }),
        )
      : el("div");
    trayShown = new Set(state.chosen.map((c) => c.url));
    tray.replaceWith(newTray);
    tray = newTray;
    const newError = state.error && !p ? el("div", { class: "error" }, state.error, screenButton(tab)) : el("div");
    error.replaceWith(newError);
    error = newError;
    light();
  };
  return box;
}

// ── A tab's screen (Settings' phone_screen) ──
// The tab's Claude pane as it is drawn at the computer, full screen over the
// channel with ‹ back to it, for what the channel can't show (a new kind of
// prompt, a dialog, an MCP server's form): read from `claude-screen` every
// half second while it is open and never while it is closed, its width fitted
// to the phone in a monospaced font, a pinch zooming it and a drag panning it,
// the pane itself never resized. The keys a phone's keyboard lacks, in two
// rows over the field (Esc, Ctrl, Tab and Shift-Tab, then ←, ↑, ↓, → and
// Enter), are hidden as it opens, and the keyboard button at the field's left
// shows and hides them. Ctrl lights on a tap and goes with the next key
// alone, a button or a letter typed, and a second tap puts it out. The field
// types what is given into the pane as it is, and the computer presses Enter
// after it, but where that would choose a menu's option the words didn't name
// (a number is taken at once, and words do nothing in most menus). The server
// refuses both once Claude has left the pane, and the view says why.

// How long a read or a press of the screen may take before it is given up,
// a press given up dropping the ones after it.
const SCREEN_WAIT_MS = 5000;
// How far the computer's clock is ahead of the phone's, from the last read.
let screenClock = 0;
const SCREEN_MS = 500; // how often the open screen is read again
const SCREEN_ZOOM_MOST = 4;
let screenShown = null; // { n, index, box, pan, term, error, keys, keysButton, ctrl, ctrlLit, field, timer, reading, again, said, zoom, data, pinch }

// "Show the screen", a button of the channel's, while Settings offers it.
function screenButton(tab) {
  if (!state.screen || !tab) return null;
  return el("button", { class: "option screen-open", onclick: () => openScreen(number(tab)) }, "Show the screen");
}

// What a character takes on a terminal's screen: two columns for the wide
// ones (East Asian, emoji), one for the rest.
function columns(text) {
  let n = 0;
  for (const ch of text) {
    const c = ch.codePointAt(0);
    const wide =
      (c >= 0x1100 && c <= 0x115f) ||
      (c >= 0x2e80 && c <= 0xa4cf) ||
      (c >= 0xac00 && c <= 0xd7a3) ||
      (c >= 0xf900 && c <= 0xfaff) ||
      (c >= 0xfe30 && c <= 0xfe4f) ||
      (c >= 0xff00 && c <= 0xff60) ||
      (c >= 0xffe0 && c <= 0xffe6) ||
      (c >= 0x1f300 && c <= 0x1faff) ||
      (c >= 0x20000 && c <= 0x3fffd);
    n += wide ? 2 : 1;
  }
  return n;
}

function openScreen(n) {
  closeScreen();
  const tab = state.tabs.find((t) => number(t) === n);
  if (!tab) return;
  const term = el("div", { class: "term", role: "img", "aria-label": "Tab " + tab.index + "'s screen" });
  const pan = el("div", { class: "term-pan" }, term);
  const error = el("div", { class: "error", hidden: true });
  const key = (label, name, words) => el("button", { class: "key", "aria-label": words || label, onclick: () => pressKey(name) }, label);
  const ctrl = el("button", { class: "key ctrl", "aria-pressed": "false", onclick: () => lightCtrl(!screenShown.ctrlLit) }, "Ctrl");
  const keys = el(
    "div",
    { class: "keys" },
    el("div", { class: "key-row" }, key("Esc", "Escape", "Escape"), ctrl, key("Tab", "Tab"), key("⇧Tab", "BTab", "Shift-Tab")),
    el("div", { class: "key-row" }, key("←", "Left", "Left"), key("↑", "Up", "Up"), key("↓", "Down", "Down"), key("→", "Right", "Right"), key("Enter", "Enter")),
  );
  const keysButton = el("button", { class: "icon keys-button", onclick: () => showKeys(screenShown.keys.hidden) });
  const field = el("input", {
    type: "text",
    name: "typed",
    autocomplete: "off",
    autocorrect: "off",
    autocapitalize: "off",
    spellcheck: "false",
    enterkeyhint: "send",
    placeholder: "Type into the screen",
  });
  const typeIt = el("button", { class: "icon send", "aria-label": "Send" }, "➤");
  const typeNow = () => {
    const text = field.value;
    if (!text) return;
    field.value = "";
    lightCtrl(false);
    // Given back to the tab's field when it doesn't land (`givenBack`).
    sendKeys({ text, enter: true }, (p) => p.lost.push(text));
  };
  typeIt.addEventListener("click", typeNow);
  field.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      typeNow();
    }
  });
  // With Ctrl lit, the next letter typed goes as Ctrl and that letter, alone.
  field.addEventListener("input", (e) => {
    if (!screenShown || !screenShown.ctrlLit || !e.data) return;
    // The letter just typed, before the caret, taken back out.
    const ch = [...e.data].pop();
    const at = field.selectionStart == null ? field.value.length : field.selectionStart;
    field.value = field.value.slice(0, at - ch.length) + field.value.slice(at);
    if (field.setSelectionRange) field.setSelectionRange(at - ch.length, at - ch.length);
    pressKey(ch.toLowerCase());
  });
  const head = el(
    "div",
    { class: "head" },
    el("button", { class: "icon", "aria-label": "Back to the channel", onclick: () => closeScreen() }, "‹"),
    el("span", { class: "title" }, "Tab " + tab.index + " · " + (tab.name || "")),
    el("span", { class: "chip" }, "screen"),
  );
  const box = el("div", { class: "screen term-screen" }, head, pan, error, el("div", { class: "term-keys" }, keys, el("div", { class: "composer" }, keysButton, field, typeIt)));
  screenShown = { n, index: tab.index, box, pan, term, error, keys, keysButton, ctrl, ctrlLit: false, field, timer: null, reading: false, again: false, said: "", zoom: 1, data: null, pinch: null };
  showKeys(false);
  givenBack(n);
  pinchable(pan);
  document.body.append(box);
  readScreen();
}

function closeScreen() {
  if (!screenShown) return;
  // What is in its field stays the tab's, for the next opening.
  const left = screenShown.field.value;
  const presses = tabPresses(screenShown.n);
  if (left) presses.draft = [presses.draft, left].filter(Boolean).join(" ");
  clearTimeout(screenShown.timer);
  screenShown.box.remove();
  screenShown = null;
  // A reload held while it was open comes now.
  setTimeout(reloadIfFree, 0);
}

// The keys shown over the field or hidden, the end of the screen kept in view
// when it was. Ctrl goes out with them, since nothing would show it lit.
function showKeys(on) {
  if (!screenShown) return;
  const { pan, keys, keysButton } = screenShown;
  const atEnd = isAtEnd(pan, pan.clientHeight);
  if (!on) lightCtrl(false);
  keys.hidden = !on;
  keysButton.classList.toggle("lit", on);
  keysButton.setAttribute("aria-expanded", String(on));
  keysButton.setAttribute("aria-label", on ? "Hide the keys" : "Show the keys");
  if (atEnd) pan.scrollTop = pan.scrollHeight;
}

function lightCtrl(on) {
  if (!screenShown) return;
  screenShown.ctrlLit = on;
  screenShown.ctrl.classList.toggle("lit", on);
  screenShown.ctrl.setAttribute("aria-pressed", on ? "true" : "false");
}

// A key by its name as the computer names it, Ctrl going with it if lit.
function pressKey(name) {
  if (!screenShown) return;
  const lit = screenShown.ctrlLit;
  lightCtrl(false);
  sendKeys({ keys: [lit ? "C-" + name : name] });
}

// Keys and text go in the order they were pressed, one request at a time: a
// press waits for the one before, and once one fails the ones still waiting
// are dropped, so Enter never lands without the ↓ before it. What failed is
// said until the next press.

function tabPresses(n) {
  if (!pressesOf.has(n)) pressesOf.set(n, { chain: Promise.resolve(), dropped: 0, waiting: 0, lost: [], draft: "" });
  return pressesOf.get(n);
}

// Text that didn't land, then the draft, put back at the front of the tab's field,
// before anything typed since, a space between them since each was a message, all at once when the presses dropped with
// it have all been given up, so it keeps the order typed.
function givenBack(n) {
  const p = tabPresses(n);
  if ((!p.lost.length && !p.draft) || p.waiting > 0 || !screenShown || screenShown.n !== n) return;
  screenShown.field.value = [...p.lost, p.draft, screenShown.field.value].filter(Boolean).join(" ");
  p.lost = [];
  p.draft = "";
}

function sendKeys(body, failed) {
  const shownNow = screenShown;
  if (!shownNow) return;
  const presses = tabPresses(shownNow.n);
  shownNow.said = "";
  // Presses already made still go once the view closes; a failure then is
  // said in a toast, the view's line gone with it.
  const send = async () => {
    presses.waiting--;
    if (presses.dropped !== dropped) {
      if (failed) failed(presses);
      return givenBack(shownNow.n);
    }
    try {
      // When it is given up, by the computer's clock, so the computer
      // presses nothing that reaches it later.
      const until = Date.now() + screenClock + SCREEN_WAIT_MS;
      await whileSending(() => requestWithin("/api/tabs/" + shownNow.n + "/keys", { ...body, until }, SCREEN_WAIT_MS));
      // A view opened again while this was waiting gets its kept text now.
      givenBack(shownNow.n);
      if (screenShown === shownNow) readScreen();
    } catch (e) {
      presses.dropped++;
      if (failed) failed(presses);
      givenBack(shownNow.n);
      // A press whose answer never came may have landed all the same.
      const words = e.unsure
        ? "the computer didn't answer, so it may have taken the key: check the screen before pressing it again"
        : String(e.message || e);
      if (screenShown !== shownNow) return toast("Tab " + shownNow.index + ": " + words, true);
      shownNow.said = words;
      screenSays("");
    }
  };
  const dropped = presses.dropped;
  presses.waiting++;
  presses.chain = presses.chain.then(send);
}

// What the view says: a press's failure, kept until the next press, else
// why the screen can't be read.
function screenRead() {
  screenSays("");
}

function screenSays(words) {
  if (!screenShown) return;
  const said = screenShown.said || words;
  screenShown.error.textContent = said;
  screenShown.error.hidden = !said;
}

// The screen read now, and again in a moment while the view is open: one
// read at a time, a read asked for while one is under way (after a key)
// following it at once, so the view keeps one loop and draws in order.
async function readScreen() {
  const shownNow = screenShown;
  if (!shownNow) return;
  if (shownNow.reading) {
    shownNow.again = true;
    return;
  }
  clearTimeout(shownNow.timer);
  shownNow.reading = true;
  try {
    const data = await requestWithin("/api/tabs/" + shownNow.n + "/screen", undefined, SCREEN_WAIT_MS);
    // An answer cut off is a read that failed, the last good screen kept.
    if (!data || !Array.isArray(data.lines)) throw new Error("the screen couldn't be read");
    if (typeof data.now === "number") screenClock = data.now - Date.now();
    if (screenShown !== shownNow) return;
    shownNow.data = data;
    // Drawn between touches, so a pinch or a tap on the screen isn't cut
    // short, the newest screen read drawn once the finger lifts, its line
    // of why it can't be read with it.
    betweenTouches(screenRead);
    betweenTouches(drawScreen);
  } catch (e) {
    if (screenShown !== shownNow) return;
    const words = String(e.message || e);
    betweenTouches(() => screenShown === shownNow && screenSays(words));
  } finally {
    shownNow.reading = false;
  }
  if (screenShown !== shownNow) return;
  if (shownNow.again) {
    shownNow.again = false;
    return readScreen();
  }
  shownNow.timer = setTimeout(readScreen, SCREEN_MS);
}

// The width of a character of the screen's font at 1px, measured once.
let cellRatio = 0;
function ratio(term) {
  if (cellRatio) return cellRatio;
  const probe = el("span", { class: "probe" }, "M".repeat(100));
  term.append(probe);
  const wide = probe.getBoundingClientRect ? probe.getBoundingClientRect().width : 0;
  probe.remove();
  const size = (typeof getComputedStyle === "function" && parseFloat(getComputedStyle(term).fontSize)) || 10;
  if (wide) cellRatio = wide / 100 / size;
  return cellRatio || 0.6;
}

// The screen's size fitted to the phone's width, times the zoom.
function fitScreen() {
  const s = screenShown;
  if (!s || !s.data) return;
  const width = s.pan.clientWidth || 360;
  const fitted = width / ((s.data.cols || 80) * ratio(s.term));
  s.term.style.fontSize = fitted * s.zoom + "px";
}

function drawScreen() {
  const s = screenShown;
  const d = s && s.data;
  if (!d) return;
  // The terminal's own text and background, else the app's dark ones.
  for (const [name, color] of [["--term-fg", d.fg], ["--term-bg", d.bg]]) {
    if (color) s.box.style.setProperty(name, color);
    else s.box.style.removeProperty(name);
  }
  fitScreen();
  const [cx, cy] = d.cursor || [-1, -1];
  const rows = [];
  for (let y = 0; y < (d.rows || d.lines.length); y++) {
    const runs = d.lines[y] || [];
    const row = el("div", { class: "term-row" });
    let col = 0;
    for (const [text, fg, bg, look] of runs) {
      const wide = columns(text);
      if (y === cy && cx >= col && cx < col + wide) {
        // The cursor's cell drawn apart, reversed.
        const chars = [...text];
        let at = col;
        let i = 0;
        while (i < chars.length && at + columns(chars[i]) <= cx) at += columns(chars[i++]);
        row.append(...[run(chars.slice(0, i).join(""), fg, bg, look), run(chars[i] || " ", fg, bg, look, true), run(chars.slice(i + 1).join(""), fg, bg, look)].filter(Boolean));
      } else if (text) row.append(run(text, fg, bg, look));
      col += wide;
    }
    if (y === cy && cx >= col) row.append(...[run(" ".repeat(cx - col), null, null, 0), run(" ", null, null, 0, true)].filter(Boolean));
    rows.push(row);
  }
  s.term.replaceChildren(...rows);
}

// A run of the screen's text in its colors and look (bold 1, italic 2,
// underlined 4, reversed 8, dim 16).
function run(text, fg, bg, look, cursor) {
  if (!text) return null;
  const reversed = !!(look & 8) !== !!cursor;
  const ink = reversed ? bg || "var(--term-bg)" : fg;
  const paper = reversed ? fg || "var(--term-fg)" : bg;
  const cls = [look & 1 ? "t-b" : "", look & 2 ? "t-i" : "", look & 4 ? "t-u" : "", look & 16 ? "t-d" : ""].filter(Boolean).join(" ");
  const node = el("span", { class: cls || null }, text);
  // Through the style's properties, which the page's CSP allows, never a
  // style attribute, which it doesn't.
  if (ink) node.style.color = ink;
  if (paper) node.style.background = paper;
  return node;
}

// Two fingers zoom the screen, from its fitted width up to four times it,
// about where they are; one drags it, as the box scrolls.
function pinchable(pan) {
  const apart = (t) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY);
  pan.addEventListener(
    "touchstart",
    (e) => {
      if (e.touches.length === 2 && screenShown) screenShown.pinch = { from: apart(e.touches), zoom: screenShown.zoom };
    },
    { passive: true },
  );
  pan.addEventListener(
    "touchmove",
    (e) => {
      const s = screenShown;
      if (!s || !s.pinch || e.touches.length !== 2) return;
      e.preventDefault();
      const r = pan.getBoundingClientRect();
      const mx = (e.touches[0].clientX + e.touches[1].clientX) / 2 - r.left;
      const my = (e.touches[0].clientY + e.touches[1].clientY) / 2 - r.top;
      const was = s.zoom;
      s.zoom = Math.min(SCREEN_ZOOM_MOST, Math.max(1, (s.pinch.zoom * apart(e.touches)) / s.pinch.from));
      const k = s.zoom / was;
      fitScreen();
      pan.scrollLeft = (pan.scrollLeft + mx) * k - mx;
      pan.scrollTop = (pan.scrollTop + my) * k - my;
    },
    { passive: false },
  );
  const end = (e) => {
    if (screenShown && e.touches.length < 2) screenShown.pinch = null;
  };
  pan.addEventListener("touchend", end, { passive: true });
  pan.addEventListener("touchcancel", end, { passive: true });
}

function toDrawer() {
  closeScreen();
  // As openTab does, a view open over it closes first.
  const overAView = history.state && history.state.view;
  if (overAView) return closePanel(() => toDrawer());
  state.open = null;
  setAddress("");
  followShown();
  render();
}

function channelHead(tab) {
  const [m, kind] = markOf(tab);
  const chip = tab.state === "waiting" ? ["waiting", "y"] : tab.state === "done" ? ["done", "g"] : tab.state === "idle" ? ["idle", ""] : ["working", "b"];
  return el(
    "div",
    { class: "head" + (state.whole ? " whole" : "") },
    el("button", { class: "icon menu", "aria-label": "Tabs", onclick: () => slide(true, toDrawer) }, "☰"),
    computerName(),
    follow(el("span", { class: "mark " + kind }, m), "head-mark:" + number(tab), tab.needs),
    title(tab),
    follow(el("span", { class: "chip " + chip[1] }, chip[0]), "head-chip:" + number(tab)),
    menuChoices(tab).length || state.views ? el("button", { class: "icon tab-menu", "aria-label": "Tab " + tab.index + "'s menu", "aria-haspopup": "menu", onclick: () => openMenu(number(tab)) }, "⋯") : null,
  );
}

// The open tab's screen, kept while it is open: a redraw puts in a new head,
// prompt card and "doing" line, an image shown whole only when another is
// shown (so one zoomed stays zoomed), the messages only when
// the turns changed, and leaves the composer where it is, since taking a
// focused field out of the page closes the keyboard.
let shown = null; // { clientHeight (the list's as last scrolled or drawn), open, screen, head, list, above, grew, messages, drawn, count, working, arrived, now, cardKey, composer, full, fullName }

// Whether a list was at its end while it was `clientHeight` tall: the
// keyboard opening or the composer growing shortens it with no scroll, which
// leaves it at its end, where a message opened with Show all doesn't.
const isAtEnd = (list, clientHeight) => list.scrollTop + Math.max(list.clientHeight, clientHeight) >= list.scrollHeight - 40;

// Over the turns, while the ones before are read, or at the conversation's start, saying so.
function drawAbove() {
  const words = state.loadingEarlier ? "Loading earlier…" : state.turnsLoaded && !state.earlier && state.messages.length ? "Start of the conversation" : "";
  if (shown && shown.above.textContent !== words) shown.above.textContent = words;
}

function channel(stick) {
  const tab = current();
  if (!tab) {
    state.open = null;
    return drawer();
  }
  const kept = shown && shown.open === state.open && shown.screen.parentNode === app && !shown.screen.classList.contains("going") ? shown : null;
  const atEnd = !kept || isAtEnd(kept.list, kept.clientHeight);
  const top = kept ? kept.list.scrollTop : 0;
  const tall = kept ? kept.list.scrollHeight : 0;
  if (!kept) {
    const messages = el("div", { class: "messages" });
    const now = el("div", { class: "now" });
    const above = el("div", { class: "above" });
    const list = el("div", { class: "channel" }, above, messages, now);
    list.addEventListener("scroll", wantEarlier, { passive: true });
    list.addEventListener("scroll", () => { if (shown && shown.list === list) shown.clientHeight = list.clientHeight; }, { passive: true });
    const head = el("div", { class: "head" });
    const box = composer();
    const whole = el("div");
    shown = { clientHeight: 0, open: state.open, screen: el("div", { class: "screen channel-screen" }, head, list, box, whole), head, list, above, grew: false, messages, drawn: null, count: 0, arrived: null, now, cardKey: "", composer: box, full: whole, fullName: null };
    swipeable(shown.screen);
    app.replaceChildren(shown.screen);
  }
  const head = channelHead(tab);
  shown.head.replaceWith(head);
  shown.head = head;
  const working = tab.state === "working" || tab.state === "background";
  // A tab in the background (a Monitor, a /loop between runs) has ended its turn.
  const answering = tab.state === "working";
  drawAbove();
  if (shown.drawn !== state.messages || shown.count !== state.messages.length || shown.working !== answering) {
    // A message or row not drawn before arrived while the channel was open,
    // and rises in; the first load, a redraw of the same turns and steps
    // opened or folded move nothing.
    const before = shown.arrived ? new Map(shown.arrived) : null;
    const drawn = turns(state.messages, answering);
    const nodes = drawn.map((m, i, all) => {
      const node = message(m, i, all);
      const k = arrivalKey(m);
      const left = before && before.get(k);
      if (moves && before && !left && !shown.grew) node.classList.add("coming");
      if (left) before.set(k, left - 1);
      return node;
    });
    shown.messages.replaceChildren(...nodes);
    shown.drawn = state.messages;
    shown.count = state.messages.length;
    shown.working = answering;
    shown.arrived = null;
    if (state.turnsLoaded) {
      shown.arrived = new Map();
      for (const m of [...state.messages, ...drawn.filter((d) => d.who === "steps")]) shown.arrived.set(arrivalKey(m), (shown.arrived.get(arrivalKey(m)) || 0) + 1);
    }
  } else {
    // Kept, so their times ("now", "3m ago") are worked out again in place.
    for (const when of shown.messages.querySelectorAll(".when")) when.textContent = ago(when.at);
  }
  const newCard = card(tab);
  const cardKey = tab.prompt ? "prompt:" + tab.prompt.id : newCard && tab.unread ? "unread" : newCard ? "answered" : "";
  const oldCard = shown.now.querySelector(".card");
  const wasTall = oldCard ? oldCard.getBoundingClientRect().height : 0;
  shown.now.replaceChildren(...[newCard, working ? workingLine(tab) : null].filter(Boolean));
  if (moves && kept && newCard && cardKey !== shown.cardKey) {
    const folds = cardKey === "answered" && shown.cardKey && shown.cardKey.startsWith("prompt:") && wasTall;
    if (folds) shown.folding = { at: Date.now(), wasTall };
    else play("card:" + cardKey, "coming", ms("--move"));
  }
  // Drawn again mid-way, the card carries on rising or folding.
  if (newCard) resume(newCard, "card:" + cardKey);
  const foldGone = shown.folding ? Date.now() - shown.folding.at : Infinity;
  if (newCard && cardKey === "answered" && foldGone < ms("--move")) fold(newCard, shown.folding.wasTall, foldGone);
  shown.cardKey = cardKey;
  shown.composer.sync(tab);
  // The same image stays as it was, zoomed or not, as the channel updates.
  if (shown.fullName !== state.full) {
    const whole = full() || el("div");
    shown.full.replaceWith(whole);
    shown.full = whole;
    shown.fullName = state.full;
  }
  // Turns inserted above keep what was on screen where it was.
  const grew = kept && shown.grew;
  shown.grew = false;
  if (stick || (atEnd && !grew)) shown.list.scrollTop = shown.list.scrollHeight;
  else scrollListTo(shown.list, grew ? top + shown.list.scrollHeight - tall : top);
  shown.clientHeight = shown.list.clientHeight;
}

// What tells a message from the others for its arrival: who sent it and its
// words, not its time, which the copy shown as it was sent has its own of.
const arrivalKey = (m) => (m.who === "steps" ? "steps\u0000" + m.key : m.who + "\u0000" + (m.text || "") + "\u0000" + (m.images || m.looks || []).join(" "));

// An answered card folds from the prompt's height down to its "You answered"
// line, its words fading in; with reduced motion it only fades.
function fold(card, wasTall, gone) {
  if (!moves || !card.animate) return;
  const timing = { duration: ms("--move"), easing: EASE };
  const tall = card.getBoundingClientRect().height;
  const at = (a) => { a.currentTime = gone; };
  if (!still() && tall) {
    card.style.transformOrigin = "top";
    at(card.animate([{ transform: "scaleY(" + wasTall / tall + ")" }, { transform: "none" }], timing));
  }
  for (const kid of card.children) at(kid.animate([{ opacity: 0 }, { opacity: 1 }], timing));
}

// Swiping right in a channel (board 164's second phone): the drawer drawn
// under the channel once the touch moves right more than up or down, the
// channel following the finger. Let go past a third of the screen's width,
// or flicked right, it opens the drawer as ☰ does; otherwise it slides back.
// A touch in the composer's field, its tray of images or an image shown
// whole is theirs.
const SWIPE_DECIDES = 10; // px moved before a touch counts as sideways or not
const SWIPE_FLICK = 0.5; // px a millisecond rightward that open the drawer however far it went
const SWIPE_FLICK_MS = 100; // a flick lets go within this of its last move
let swipe = null; // { screen, x, y, dx, at, speed, under, wanted, buzzed, sliding }: the touch under way, or the slide after it

function swipeable(screen) {
  screen.addEventListener("touchstart", (e) => {
    if (swipe && swipe.sliding) return;
    // A second finger mid-swipe sends the channel back, as a cancel does.
    if (swipe && swipe.under) return end({ type: "touchcancel" });
    swipe = null;
    if (e.touches.length !== 1 || e.target.closest("textarea, .tray, .full")) return;
    const t = e.touches[0];
    swipe = { screen, x: t.clientX, y: t.clientY, dx: 0, at: e.timeStamp, speed: 0, under: null, wanted: null };
  }, { passive: true });
  screen.addEventListener("touchmove", (e) => {
    if (!swipe || swipe.sliding || swipe.screen !== screen || e.touches.length !== 1) return;
    const t = e.touches[0];
    const dx = t.clientX - swipe.x;
    const dy = t.clientY - swipe.y;
    if (!swipe.under) {
      if (Math.max(Math.abs(dx), Math.abs(dy)) < SWIPE_DECIDES) return;
      const stillOpen = state.open && screen.parentNode === app;
      if (dx <= Math.abs(dy) || !stillOpen) {
        swipe = null;
        return;
      }
      swipe.under = drawerScreen();
      // A second finger on the drawer uncovered ends it too.
      swipe.under.addEventListener("touchstart", () => end({ type: "touchcancel" }), { passive: true });
      app.insertBefore(swipe.under, screen);
      app.classList.add("swiping");
    }
    e.preventDefault();
    const elapsed = e.timeStamp - swipe.at;
    if (elapsed > 0) swipe.speed = (dx - swipe.dx) / elapsed;
    swipe.at = e.timeStamp;
    swipe.dx = Math.max(0, dx);
    // Once a swipe, as it crosses where letting go opens the drawer.
    if (!swipe.buzzed && swipe.dx > window.innerWidth / 3) {
      swipe.buzzed = true;
      buzz();
    }
    screen.style.transform = "translateX(" + swipe.dx + "px)";
  }, { passive: false });
  const end = (e) => {
    if (!swipe || swipe.sliding || swipe.screen !== screen) return;
    const done = swipe;
    swipe = null;
    if (!done.under) return;
    const opens = e.type === "touchend" && (done.dx > window.innerWidth / 3 || (done.speed > SWIPE_FLICK && e.timeStamp - done.at < SWIPE_FLICK_MS));
    // With reduced motion, the channel fades out as the drawer opens, or is
    // put back at once, rather than sliding.
    const lasts = still() ? (opens ? ms("--quick") : 0) : ms("--slide");
    if (still()) {
      screen.style.transition = "opacity " + lasts + "ms " + EASE;
      screen.style.transform = "";
      if (opens) screen.style.opacity = "0";
    } else {
      screen.style.transition = "transform " + lasts + "ms " + EASE;
      screen.style.transform = opens ? "translateX(100%)" : "";
    }
    // Held off until the slide ends, so no redraw lands mid-slide.
    swipe = { screen, under: done.under, wanted: done.wanted, sliding: true };
    setTimeout(() => {
      const wanted = swipe.wanted;
      swipe = null;
      app.classList.remove("swiping");
      screen.style.transition = "";
      screen.style.transform = "";
      screen.style.opacity = "";
      if (opens) {
        screen.remove();
        toDrawer();
        return;
      }
      done.under.remove();
      if (wanted) render(wanted.stick);
    }, lasts);
  };
  screen.addEventListener("touchend", end);
  screen.addEventListener("touchcancel", end);
}

function render(stick) {
  if (!state.me || !state.me.paired) return;
  if (swipe && swipe.under) {
    swipe.wanted = { stick: !!stick || !!(swipe.wanted && swipe.wanted.stick) };
    return;
  }
  if (state.open) channel(stick);
  else drawer(true);
  reloadIfFree();
}

// ── Mission control's panel (boards 185 to 187) ──
// A panel swiped in from the right edge, on a channel or the drawer, or
// opened from a channel's ⋯: mission control's Landing, Autopilot, PRs, CI
// Notifications and Usage views as the computer sends them (`viewFrom`),
// each a 56 row with what needs you counted; a tap on one slides its items
// in full screen, over the panel, under mission control's groups, with ‹
// (or the phone's back) back to the panel's list, and a swipe right from
// its left edge putting the panel away with it; a tap on an item opens its menu,
// the options the phone can do: going to a tab opens its channel, opening
// or copying a link happens here, and the rest runs on the computer, asked
// first where the option says so. A swipe right, or a tap on the dimmed
// strip at its left, puts it away. Off with Settings' phone_views, the
// stream carries no views and none of it shows.
//
// A tab's own views (boards 189 and 190): on a channel whose tab the stream
// gives `tab_views` (Settings' phone_tab_views, null while it or phone_views is off), the
// panel is full screen, with no strip, and the swipe opens it on its list,
// the tab's section (its PR, its ticket and its note, only those it has)
// above mission control's views, a tab with none saying so. A tap on a row
// opens its view, read only, asked for whole; ‹ (or the phone's
// back) goes to the list, and a swipe right on the list, or on a view from
// its left edge, puts the whole panel away, the view and the list sliding
// out together as one.

const EDGE = 24; // px from the right edge a swipe starts the panel from
const REFRESH_MS = 60000; // the least time between asking PRs or CI again
const HINT = "mc-hint-shown"; // the toast was shown, kept on this phone
let panelLayer = null; // { layer, panel, strip, screen }: the panel while it shows, screen the view open over it
let edge = null; // { x, y, dx, at, speed, decided, opening }: an edge swipe under way

// Whether the toast was shown, kept on this phone alone; a page without
// storage shows it each time.
function hinted(set) {
  try {
    if (set) localStorage.setItem(HINT, "1");
    return !!localStorage.getItem(HINT);
  } catch (_) {
    return false;
  }
}

const viewOf = (key) => (state.views || []).find((v) => v.key === key);
const isTabView = (key) => typeof key === "string" && key.startsWith("tab:");
const openTabNow = () => (state.open ? state.tabs.find((t) => number(t) === state.open) || null : null);

// The open tab's views as the stream lists them, PR, ticket and note in
// that order, only those it has; null with no tab open or with them off.
function tabViews() {
  const t = openTabNow();
  return t && Array.isArray(t.tab_views) ? t.tab_views : null;
}

const tabRowOf = (key) => (tabViews() || []).find((r) => "tab:" + r.kind === key);

// The panel put away, and the history step an open view added taken back
// before `then` runs, so a tab it opens is named on the page's own step.
function closePanel(then) {
  state.panel = null;
  state.tabView = null;
  if (panelLayer) {
    const { layer } = panelLayer;
    const nodes = moving(panelLayer);
    panelLayer = null;
    slidePanel(layer, nodes, false, () => layer.remove());
  }
  unwind(then);
}

let unwinding = null; // what runs once the view's history step is taken back

// Takes back the step in the page's history that opening a view added, then
// runs `then`; at once when there is none.
function unwind(then) {
  const pushed = history.state && history.state.view && typeof history.back === "function";
  if (!pushed) return then && then();
  if (unwinding) return;
  unwinding = then || (() => {});
  history.back();
}

// What moves as the panel slides: the panel, and a view open over it
// beside the strip, which isn't in it as a full-screen panel's view is.
function moving(pl) {
  return pl.screen && !pl.panel.contains(pl.screen) ? [pl.panel, pl.screen] : [pl.panel];
}

// The panel slides in or out as swipeable slides a channel: over --slide, or,
// with Reduce Motion, fading.
function slidePanel(layer, nodes, opens, then) {
  const lasts = still() ? ms("--quick") : ms("--slide");
  const strip = layer.querySelector(".panel-strip");
  if (still()) {
    // Where a swipe left it, it comes to rest at once and only fades.
    for (const n of nodes) n.style.transform = "";
    if (strip) strip.style.opacity = "";
    layer.style.transition = "opacity " + lasts + "ms " + EASE;
    layer.style.opacity = opens ? "1" : "0";
  } else {
    for (const n of nodes) {
      n.style.transition = "transform " + lasts + "ms " + EASE;
      n.style.transform = opens ? "" : "translateX(100%)";
    }
    if (strip) {
      strip.style.transition = "opacity " + lasts + "ms " + EASE;
      strip.style.opacity = opens ? "1" : "0";
    }
  }
  setTimeout(() => {
    for (const n of nodes) n.style.transition = "";
    if (strip) strip.style.transition = "";
    if (then) then();
  }, lasts);
}

// Full screen, with no strip, on a channel whose tab has its views on.
function panelLayerNode() {
  const full = !!tabViews();
  const strip = el("div", { class: "panel-strip", onclick: () => closePanel() });
  const panel = el("div", { class: "panel", role: "dialog", "aria-label": full ? "Views" : "Mission control" });
  const layer = el("div", { class: "panel-layer" + (full ? " whole" : "") }, strip, panel);
  panelSwipe(panel, 0, () => [panel], () => closePanel(), () => slidePanel(panelLayer.layer, [panel], true));
  return { layer, panel, strip, screen: null, full };
}

// Opened from ⋯ or a swipe that went far enough, on its list, slid in
// from where it is.
function openPanel(from) {
  if (!state.views) return;
  hinted(true);
  if (state.menu) closeMenu();
  state.panel = { view: null, shown: null };
  if (!panelLayer) {
    panelLayer = from || panelLayerNode();
    if (!from) {
      panelLayer.panel.style.transform = still() ? "" : "translateX(100%)";
      if (still()) panelLayer.layer.style.opacity = "0";
      panelLayer.strip.style.opacity = still() ? "" : "0";
      document.body.append(panelLayer.layer);
      // Laid out at its start before it slides.
      void panelLayer.panel.offsetWidth;
    }
  }
  drawPanel();
  slidePanel(panelLayer.layer, [panelLayer.panel], true);
}

// The panel on its list of views, and the view open over it, if any, each
// keeping where it was scrolled to as the stream redraws them.
function drawPanel() {
  if (!panelLayer || !state.panel) return;
  const key = state.panel.view;
  const tabbed = isTabView(key);
  const view = key && (tabbed ? tabRowOf(key) : viewOf(key));
  if (key && !view) {
    closeView();
    unwind();
  }
  // The tab's views gone while it shows (turned off, or the tab closed):
  // back to board 185's look once no view is over the list.
  if (panelLayer.full && !tabViews() && !panelLayer.screen) {
    panelLayer.full = false;
    panelLayer.layer.className = "panel-layer";
    panelLayer.panel.setAttribute("aria-label", "Mission control");
  }
  const head = el(
    "div",
    { class: "head" },
    el("button", { class: "icon", "aria-label": "Close mission control", onclick: () => closePanel() }, "›"),
    el("span", { class: "title" }, panelLayer.full ? "Views" : "Mission control"),
  );
  // A view of a full-screen panel is in it, so it moves with the panel as a
  // swipe puts it away.
  const inside = panelLayer.full && panelLayer.screen;
  fill(panelLayer.panel, head, viewList(), "", inside && panelLayer.panel.contains(panelLayer.screen) ? panelLayer.screen : null);
  if (!view) return;
  const top = tabbed ? tabViewHead(view) : viewHead(view);
  const items = tabbed ? tabViewBody(view) : viewItems(view);
  if (!panelLayer.screen) {
    const screen = el("div", { class: "panel-view", role: "dialog", "aria-label": view.title });
    // A swipe right on the view puts the whole panel away, the view and
    // the list moving as one, so the list never shows alone beside the channel.
    panelSwipe(screen, EDGE, () => moving(panelLayer), () => closePanel(), () => slidePanel(panelLayer.layer, moving(panelLayer), true));
    panelLayer.screen = screen;
    (panelLayer.full ? panelLayer.panel : panelLayer.layer).append(screen);
    fill(screen, top, items, key);
    slideView(screen, true, true);
    return;
  }
  fill(panelLayer.screen, top, items, key);
}

// `keep`, a view open in the panel, stays where it is, never taken out
// and put back, which would lose where it was scrolled to.
function fill(node, head, list, key, keep) {
  const old = node.querySelector(".panel-list");
  const kept = old && old.viewKey === key ? old.scrollTop : 0;
  list.viewKey = key;
  if (keep) {
    for (const k of [...node.children]) if (k !== keep) k.remove();
    node.prepend(head, list);
  } else node.replaceChildren(head, list);
  list.scrollTop = kept;
}

// A view slides in from the right over the panel as it opens and out as
// it closes, over --slide as the panel does, at once with Reduce Motion.
function slideView(screen, opens, from) {
  if (still()) {
    screen.style.transform = opens ? "" : "translateX(100%)";
    return;
  }
  if (from) {
    screen.style.transform = "translateX(100%)";
    // Laid out at its start before it slides.
    void screen.offsetWidth;
  }
  const lasts = ms("--slide");
  screen.style.transition = "transform " + lasts + "ms " + EASE;
  screen.style.transform = opens ? "" : "translateX(100%)";
  setTimeout(() => (screen.style.transition = ""), lasts);
}

// Back from a view, taking back the step opening it added to the page's
// history, as the phone's own back does.
function back() {
  unwind(() => closeView());
}

// The view put away, the panel showing on its list under it.
function closeView() {
  if (state.panel) state.panel.view = null;
  if (!panelLayer || !panelLayer.screen) return;
  const screen = panelLayer.screen;
  panelLayer.screen = null;
  slideView(screen, false);
  if (still()) screen.remove();
  else setTimeout(() => screen.remove(), ms("--slide"));
}

function viewHead(view) {
  return el(
    "div",
    { class: "head" },
    el("button", { class: "icon", "aria-label": "Back to the views", onclick: () => back() }, "‹"),
    el("span", { class: "title" }, view.title),
    view.acts && view.acts.length
      ? el("button", { class: "icon tab-menu", "aria-label": view.title + "'s menu", "aria-haspopup": "menu", onclick: () => viewMenu(view.key) }, "⋯")
      : null,
  );
}

// The views, each a row: its name, a line of what it holds, and what needs
// you counted at the right with the first one's mark and tone, no count
// when nothing does.
function viewList() {
  const list = el("div", { class: "panel-list drawer" + (state.live ? "" : " off") });
  const rows = tabViews();
  if (rows) {
    const t = openTabNow();
    const group = el("div", { class: "group tab-views" }, el("div", { class: "label " + hue(t) }, el("span", {}, "Tab " + t.index + " · " + t.name), el("span", {})));
    if (!rows.length) group.append(el("div", { class: "empty" }, "No PR, ticket or note yet."));
    for (const r of rows) {
      const key = "tab:" + r.kind;
      group.append(
        el(
          "button",
          { class: "row view-row" + (state.panel && state.panel.shown === key ? " shown" : ""), "data-tab-view": r.kind, onclick: () => openView(key) },
          el("span", { class: "mark " + (r.tone || "idle") }, r.mark || "○"),
          el("span", { class: "name" }, r.title),
          el("span", {}),
          el("span", { class: "sub" }, r.line),
        ),
      );
    }
    list.append(group, el("div", { class: "group" }, el("div", { class: "label idle" }, el("span", {}, "Mission control"), el("span", {}))));
  }
  if (!state.views.length) list.append(el("div", { class: "empty" }, "No view of mission control's shows now."));
  for (const v of state.views) {
    list.append(
      el(
        "button",
        { class: "row view-row", "data-view": v.key, onclick: () => openView(v.key) },
        el("span", { class: "mark " + (v.tone || "idle") }, v.mark || "○"),
        el("span", { class: "name" }, v.title),
        v.needs ? el("span", { class: "count " + (v.tone || "") }, v.needs) : el("span", {}),
        el("span", { class: "sub" }, v.line),
      ),
    );
  }
  return list;
}

function openView(key) {
  state.panel.view = key;
  // A step in the page's history, so the phone's back gesture closes it.
  if (typeof history.pushState === "function") history.pushState({ view: key }, "");
  if (isTabView(key)) {
    state.panel.shown = key;
    loadTabView(key);
    return;
  }
  drawPanel();
  // PRs and CI read again as they open, at most once a minute, so they are
  // current while the computer's lookups pause with you away.
  const v = viewOf(key);
  const again = v && (v.acts || []).find((a) => /^Read .* again now$/.test(a.label) && !a.asks);
  const last = state.refreshed[key] || 0;
  if (again && Date.now() - last > REFRESH_MS) {
    state.refreshed[key] = Date.now();
    runIt(key, null, again).catch(() => {});
  }
}

// The tab's view of `key` read from the computer, "Loading…" meanwhile,
// kept while the stream redraws the panel; drawn once it answers if it
// still shows.
async function loadTabView(key) {
  const n = state.open;
  const kind = key.replace(/^tab:/, "");
  const at = n + ":" + kind;
  if (!(state.tabView && state.tabView.key === at && state.tabView.data)) state.tabView = { key: at, data: null, error: "" };
  state.tabViewOf = listedAs(kind);
  drawPanel();
  try {
    const id = (openTabNow() || {})[kind];
    if (!id) throw new Error("This tab hasn't one.");
    const data = WHOLE_VIEWS[kind]((await askFor({ type: kind, [kind]: id }))[kind]);
    if (state.tabView && state.tabView.key === at) state.tabView = { key: at, data, error: "" };
  } catch (e) {
    if (state.tabView && state.tabView.key === at) state.tabView.error = String(e.message || e);
  }
  if (state.panel && state.panel.view === key) betweenTouches(drawPanel);
}

// The open tab's PR or ticket as the computer lists it, which changes as it
// is read again there.
function listedNow(kind) {
  const id = (openTabNow() || {})[kind];
  return (holding.parts[THINGS[kind]] || []).find((t) => t.id === id) || null;
}

// It as compared: a PR's time is the lookups', new with each that finds
// nothing changed, and asking for its view has GitHub read again.
function listedAs(kind) {
  return JSON.stringify(listedNow(kind), (key, value) => (kind === "pr" && key === "at" ? undefined : value));
}

// A tab's view's head: ‹ to the list, its name, and its tab as a chip.
function tabViewHead(row) {
  const t = openTabNow();
  const read = state.tabView && state.tabView.data;
  return el(
    "div",
    { class: "head" },
    el("button", { class: "icon", "aria-label": "Back to the views", onclick: () => back() }, "‹"),
    el("span", { class: "title" }, (read && read.heading) || row.title),
    t ? el("span", { class: "chip" }, "tab " + t.index) : null,
    READ_AGAIN_KINDS.includes(row.kind)
      ? el("button", { class: "icon tab-menu", "aria-label": row.title + "'s menu", "aria-haspopup": "menu", onclick: () => tabViewMenu(row) }, "⋯")
      : null,
  );
}

// The views the computer reads again for the phone: a PR's and a ticket's.
const READ_AGAIN_KINDS = ["pr", "ticket"];

// A tab's PR or ticket view's ⋯ menu: Read it again.
function tabViewMenu(row) {
  state.menu = { panel: false, pane: null, tabView: "tab:" + row.kind };
  document.addEventListener("keydown", menuKeys);
  showOptions(row.title, [{ label: "Read it again" }], () => readTabViewAgain("tab:" + row.kind));
}

// "Read it again": the computer reads the PR or ticket at once, whatever
// the minute, and the view redraws in place once it has (`reloadTabView`).
async function readTabViewAgain(key) {
  closeMenu();
  const kind = key.replace(/^tab:/, "");
  const id = (openTabNow() || {})[kind];
  if (!id) return;
  try {
    await runAction("read-again", { type: kind, [kind]: id });
    toast("Reading it again…", false, true);
  } catch (e) {
    toast(String(e.message || e), true);
  }
  if (state.panel && state.panel.view === key) betweenTouches(drawPanel);
}

// The open PR or ticket view asked for again, once the computer has read it
// again, kept as it is drawn until the answer comes; and any whose read
// failed, a note's too, once the stream is `back`.
function reloadTabView(back) {
  const key = state.panel && state.panel.view;
  if (!isTabView(key)) return;
  const kind = key.replace(/^tab:/, "");
  const { data, error } = state.tabView || {};
  const wasReading = !!(data && data.again && data.again.reading);
  const listed = listedNow(kind);
  const hasBeenRead = wasReading && !!listed && !listed.read.reading;
  const hasChanged = READ_AGAIN_KINDS.includes(kind) && (hasBeenRead || listedAs(kind) !== state.tabViewOf);
  if (hasChanged || (back && error)) loadTabView(key);
}

// Under the header, dim: why the copy shown wasn't read again (it failed,
// or its service is off), and when it was last read.
function staleLine(again) {
  if (!again || !again.failed) return null;
  const when = again.read_at ? " Last read " + ago(again.read_at) + "." : again.held ? "" : " Never read.";
  return el("div", { class: "tv-stale" }, again.failed + when.replace(" now.", " just now."));
}

const CHIP_OF_TONE = { passed: "g", needs: "y", working: "b", failed: "r", landing: "m" };

// Its Markdown as the channel renders Claude's replies.
const rendered = (text) => (md ? markdown(text) : el("div", { class: "body" }, text));

// A tab's PR, ticket or note as its view on the phone draws it (board
// 189), read only: its title (a link to it, opening on the phone), its
// state as chips, a PR's checks, the failing and running ones by name, and
// its text.
function tabViewBody(row) {
  const list = el("div", { class: "panel-list tab-view" + (state.live ? "" : " off") });
  const tv = state.tabView;
  const read = tv && tv.data;
  // A read that failed says so, over the copy read before when there is one.
  if (tv && tv.error) {
    list.append(el("div", { class: "empty refused" }, tv.error));
    if (!read) return list;
  }
  if (!read) {
    list.append(el("div", { class: "empty" }, "Loading…"));
    return list;
  }
  const kind = row.kind;
  const stale = staleLine(read.again);
  if (stale) list.append(stale);
  if (kind !== "note" && read.title) {
    const title = read.url ? el("a", { href: read.url, target: "_blank", rel: "noopener noreferrer" }, read.title) : read.title;
    list.append(el("div", { class: "tv-title" }, title));
  }
  if (read.chips && read.chips.length) {
    list.append(el("div", { class: "tv-chips" }, read.chips.map((c) => el("span", { class: "chip " + (CHIP_OF_TONE[c.tone] || "") }, c.text))));
  }
  if (read.checks) {
    const checks = el("div", { class: "group" }, el("div", { class: "label " + read.checks.tone }, el("span", {}, "Checks"), el("span", {}, read.checks.said)));
    for (const c of read.checks.rows) {
      checks.append(el("div", { class: "tv-check" }, el("span", { class: "mark " + c.tone }, c.mark), el("span", { class: "name" }, c.name)));
    }
    list.append(checks);
  }
  const text = el("div", { class: "group tv-text" });
  if (kind === "pr") text.append(el("div", { class: "label idle" }, el("span", {}, "Description"), el("span", {})));
  if (read.body) text.append(rendered(read.body));
  else if (kind === "pr") text.append(el("div", { class: "empty" }, "No description."));
  else if (kind === "ticket" && !read.read && read.again && read.again.reading) text.append(el("div", { class: "empty" }, "Reading it…"));
  else if (kind === "ticket" && !read.read) text.append(el("div", { class: "empty" }, "Not read on the computer yet: M-i there reads it."));
  else text.append(el("div", { class: "empty" }, "No text."));
  list.append(text);
  return list;
}

const TONE_OF_GROUP = (items) => (items[0] && items[0].tone) || "idle";

// The Autopilot view's columns in the tones the board gives them (board 200).
const TONE_OF_COLUMN = {
  "Waiting on you": "needs",
  Working: "working",
  Landing: "landing",
  "Next up": "idle",
  Blocked: "failed",
  Landed: "passed",
  Skipped: "idle",
};

// Autopilot's run as a card over its items (board 200), from what
// `runFrom` makes of it: on,
// paused, held for failed full tests or at its limit as a chip, its tabs at once, its spend against its
// limit as a meter, when it should be done, and Pause, or Resume lit, which
// asks first; at its limit, red with no button; off, saying so with nothing
// to start it, which stays the computer's.
function autopilotCard(view) {
  const run = view.run;
  if (!run.on) {
    return el("div", { class: "pilot off" }, el("b", {}, "Autopilot is off"), el("span", { class: "sub" }, "Start it from mission control on the computer."));
  }
  const weekly = !!run.weekly;
  const limited = run.limited || weekly;
  const status = limited ? ["limited", "r"] : run.paused ? ["paused", "y"] : run.away ? ["away", "y"] : run.held ? ["held", "y"] : ["on", "g"];
  const card = el("div", { class: "pilot" + (limited ? " limited" : "") });
  const spend = run.limit > 0 ? el("span", { class: "pilot-spend" + (limited ? " r" : "") }, dollars(run.spent).replace(/\.00$/, "") + " of " + dollars(run.limit).replace(/\.00$/, "")) : el("span", {});
  card.append(el("div", { class: "top" }, el("span", { class: "chip " + status[1] }, status[0]), el("span", { class: "chip" }, run.slots + " at once"), spend));
  if (run.limit > 0) {
    const fill = el("span", { class: "fill " + (limited ? "failed" : "on") });
    fill.style.width = Math.max(0, Math.min(100, (100 * run.spent) / run.limit)) + "%";
    card.append(el("span", { class: "meter" }, fill));
  }
  const words = [];
  if (run.limited) words.push("At its limit: takes nothing new today");
  else if (weekly) words.push("At its weekly limit: takes nothing new this week");
  else if (run.paused) words.push(run.pausedAt ? "Paused since " + new Date(run.pausedAt * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "Paused");
  if (run.held) words.push(run.held.charAt(0).toUpperCase() + run.held.slice(1));
  if (run.eta && !limited) words.push(run.eta.charAt(0).toUpperCase() + run.eta.slice(1));
  if (!words.length && run.said) words.push(run.said);
  if (words.length) card.append(el("div", { class: "line" }, words.join(" · ")));
  const pilot = !limited && (view.acts || []).find((a) => a.pilot);
  if (pilot) {
    card.append(
      el(
        "button",
        { class: "option pilot-button" + (pilot.pilot === "resume" ? " lit" : ""), "data-pilot": pilot.pilot, onclick: () => pilotTap(view, pilot) },
        pilot.pilot === "resume" ? "Resume" : "Pause",
      ),
    );
  }
  return card;
}

// Pause runs at once and Resume asks first, as the view's menu would.
function pilotTap(view, o) {
  state.menu = { panel: true, view: view.key, id: null, key: optionsKey(view.acts), asking: false };
  document.addEventListener("keydown", menuKeys);
  runOption(view.key, null, o);
}

// A view's items under its groups, in its order and tones, or its own words
// for having none, needing setting up, or its last look failing.
function viewItems(view) {
  if (view.key === "usage") return usageItems(view);
  const list = el("div", { class: "panel-list drawer" + (state.live ? "" : " off") });
  const items = view.groups.reduce((n, g) => n + g.items.length, 0);
  if (view.setup) list.append(el("div", { class: "empty" }, view.setup));
  else if (!items) list.append(el("div", { class: "empty" }, view.loaded === false ? "Loading…" : view.empty || "Nothing here."));
  if (view.error) list.append(el("div", { class: "empty refused" }, view.error));
  if (view.setup) return list;
  const pilot = view.key === "autopilot" && view.run;
  if (pilot) list.prepend(autopilotCard(view));
  for (const g of view.groups) {
    const group = el("div", { class: "group" });
    const tone = (pilot && TONE_OF_COLUMN[g.title]) || TONE_OF_GROUP(g.items);
    if (g.title) group.append(el("div", { class: "label " + tone }, el("span", {}, g.title), el("span", {}, g.items.length)));
    for (const item of g.items) {
      group.append(
        el(
          "button",
          { class: "row item-row", "data-item": item.id, "aria-haspopup": "menu", onclick: () => itemMenu(view.key, item.id) },
          el("span", { class: "mark " + item.tone }, item.mark),
          el("span", { class: "name" }, item.title),
          el("span", { class: "when " + (item.tone === "idle" ? "" : item.tone) }, item.time ? ago(item.time).replace(" ago", "") : ""),
          item.detail ? el("span", { class: "sub" }, item.detail) : null,
        ),
      );
    }
    list.append(group);
  }
  return list;
}

const dollars = (n) => "$" + Number(n || 0).toFixed(2);

// The Usage view, drawn from its numbers:
// each limit a meter of the kit (board 184) in its tone, with its percent,
// when it resets and, when its pace runs over, where that pace ends up;
// today's and the week's spend; today's top tabs by spend, a tap on an
// open one opening its channel. Nothing on it acts on the computer.
function usageItems(view) {
  const list = el("div", { class: "panel-list drawer usage" + (state.live ? "" : " off") });
  const u = view.usage;
  if (!u) {
    list.append(el("div", { class: "empty" }, view.loaded === false ? "Loading…" : view.empty || "Nothing here."));
    if (view.error) list.append(el("div", { class: "empty refused" }, view.error));
    return list;
  }
  if (u.limits.length) {
    const group = el("div", { class: "group" }, el("div", { class: "label idle" }, el("span", {}, "Limits"), el("span", {})));
    for (const l of u.limits) {
      const fill = el("span", { class: "fill " + l.tone });
      fill.style.width = Math.max(0, Math.min(100, l.used)) + "%";
      const meter = el("span", { class: "meter" }, fill);
      if (l.pace !== null && l.pace !== undefined) {
        const tick = el("span", { class: "tick" });
        tick.style.left = Math.min(100, l.pace) + "%";
        meter.append(tick);
      }
      const words = [l.resets];
      if (l.over) words.push("at this pace, " + l.pace + "% by then");
      group.append(
        el(
          "div",
          { class: "limit", "data-limit": l.key },
          el("span", { class: "name" }, l.name),
          el("span", { class: "pct " + l.tone }, l.used + "%"),
          meter,
          el("span", { class: "sub" + (l.over ? " needs" : "") }, words.join(" · ")),
        ),
      );
    }
    list.append(group);
  }
  list.append(
    el(
      "div",
      { class: "group" },
      el("div", { class: "label idle" }, el("span", {}, "Spend"), el("span", {})),
      el("div", { class: "spend" }, el("span", {}, "Today"), el("b", {}, dollars(u.today))),
      el("div", { class: "spend" }, el("span", {}, "This week"), el("b", {}, dollars(u.week))),
    ),
  );
  if (u.tabs.length) {
    const group = el("div", { class: "group" }, el("div", { class: "label idle" }, el("span", {}, "Today's tabs"), el("span", {})));
    for (const t of u.tabs) {
      const n = t.pane ? String(t.pane).replace(/^%/, "") : null;
      const open = n && state.tabs.some((x) => number(x) === n);
      group.append(
        el(
          open ? "button" : "div",
          { class: "row usage-tab", onclick: open ? () => closePanel(() => openTab(n)) : null },
          el("span", { class: "mark idle" }, open ? "●" : "○"),
          el("span", { class: "name" }, t.index ? el("span", { class: "num" }, t.index) : null, t.name),
          el("span", { class: "when" }, dollars(t.spent)),
        ),
      );
    }
    list.append(group);
  }
  return list;
}

const itemOf = (view, id) => {
  for (const g of (view && view.groups) || []) {
    const found = g.items.find((i) => i.id === id);
    if (found) return found;
  }
  return null;
};

// What a menu offered, so one opened before the computer changed it is
// closed rather than acted on.
const optionsKey = (options) => JSON.stringify(options || []);

function itemMenu(key, id) {
  const item = itemOf(viewOf(key), id);
  if (!item) return;
  if (!item.options.length) return toast("Nothing to do with it from the phone.");
  state.menu = { panel: true, view: key, id, key: optionsKey(item.options), asking: false };
  document.addEventListener("keydown", menuKeys);
  showOptions(item.title, item.options, (o) => runOption(key, id, o));
}

function viewMenu(key) {
  const view = viewOf(key);
  if (!view || !view.acts.length) return;
  state.menu = { panel: true, view: key, id: null, key: optionsKey(view.acts), asking: false };
  document.addEventListener("keydown", menuKeys);
  showOptions(view.title, view.acts, (o) => runOption(key, null, o));
}

function showOptions(title, options, pick) {
  const buttons = options.map((o) => el("button", { class: "menu-option" + (/^Take it out|^Close/.test(o.label) ? " r" : ""), role: "menuitem", onclick: () => pick(o) }, o.shown || o.label));
  const box = el("div", { class: "box options", role: "menu", "aria-label": title }, boxHead(title), buttons);
  layer(box);
  if (buttons[0] && buttons[0].focus) buttons[0].focus();
}

// What the phone does itself told to the computer, which puts a
// notification away after it and records what it led to, as mission
// control does after any pick; nothing is said of it.
function told(key, id, o) {
  if (id !== null) runIt(key, id, o).catch(() => {});
}

const runIt = (key, id, o) => runAction(o.action, id === null ? { type: "view", view: key } : { type: "item", view: key, item: id }, o.given);

function runOption(key, id, o) {
  if (o.go || o.open || o.copy) told(key, id, o);
  if (o.go) {
    closeMenu();
    closePanel(() => {
      const tab = state.tabs.find((t) => String(t.id) === o.go);
      if (tab) openTab(number(tab));
      else toast("That tab isn't running Claude.", true);
    });
    return;
  }
  if (o.open) {
    closeMenu();
    window.open(o.open, "_blank", "noopener");
    return;
  }
  if (o.copy) {
    closeMenu();
    copy(o.copy);
    return;
  }
  if (o.asks) return askFirst(key, id, o);
  closeMenu();
  finish(runIt(key, id, o));
}

async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    toast("Copied " + text);
  } catch (_) {
    toast("Couldn't copy it.", true);
  }
}

// The questions the computer let go of unanswered, as it does taking up a
// new build.
const questionsGone = new Set();

// The kit's question (board 186): [Y/n], No at the left and Yes lit at the
// right, Yes the default.
async function askFirst(key, id, o) {
  const m = state.menu;
  if (m.asking) return;
  m.asking = true;
  let outcome;
  const from = line;
  try {
    outcome = await runIt(key, id, o);
  } catch (e) {
    if (state.menu === m) betweenTouches(closeMenu);
    return toast(String(e.message || e), true);
  }
  // No longer one it asks about: done already.
  if (outcome.type !== "asks") {
    if (state.menu === m) betweenTouches(closeMenu);
    return finish(outcome);
  }
  const { id: question, words } = outcome.question;
  // Its menu closed meanwhile, which is no yes.
  if (state.menu !== m) return answerQuestion(question, "no").catch(() => {});
  m.question = question;
  // The computer lets go of a question with the stream it was asked on, so
  // a phone back on another asks again, and the yes answers the same words;
  // so does one whose question went by itself.
  const agreed = async () => {
    const isGone = () => line !== from || questionsGone.has(question);
    if (!isGone()) {
      try {
        return await answerQuestion(question, "yes");
      } catch (e) {
        if (!e.refused || !isGone()) throw e;
      }
    }
    const now = await runIt(key, id, o);
    if (now.type !== "asks") return now;
    if (now.question.words === words) return answerQuestion(now.question.id, "yes");
    answerQuestion(now.question.id, "no").catch(() => {});
    throw new Error("That has changed since it was asked.");
  };
  const agree = () => {
    m.question = null;
    closeMenu();
    finish(agreed());
  };
  const title = o.shown.replace(/…$/, "");
  const yes = el("button", { class: "option lit", onclick: agree }, "Yes");
  const box = el(
    "div",
    { class: "box ask", role: "alertdialog", "aria-label": title },
    boxHead(title),
    el("div", { class: "question" }, el("b", {}, words + " "), el("span", { class: "dim" }, "[Y/n]")),
    el("div", { class: "answers" }, el("button", { class: "option", onclick: () => closeMenu() }, "No"), yes),
  );
  betweenTouches(() => {
    if (state.menu !== m) return;
    layer(box);
    if (yes.focus) yes.focus();
  });
}

// What an option came to, said once it is done.
async function finish(outcome) {
  try {
    const done = await outcome;
    buzz();
    toast(done.say || "Done.");
  } catch (e) {
    toast(String(e.message || e), true);
  }
}

// A menu the computer has changed under: its item gone or its options not
// what they were, said and closed.
function staleMenu() {
  const m = state.menu;
  if (!m || !m.panel) return;
  const view = viewOf(m.view);
  const options = !view ? null : m.id === null ? view.acts : (itemOf(view, m.id) || {}).options;
  if (!options || optionsKey(options) !== m.key) {
    closeMenu();
    toast("That has changed since the menu opened.", true);
  }
}

// A swipe right on the panel, or from an open view's left edge (starting
// within `within` px of it; 0 for anywhere), moves what `nodes` gives with
// the finger and, let go past a third of its width or flicked, puts it
// `away`, else lets it `stay`; a swipe left from the right edge, on a
// channel or the drawer, brings the panel in under the finger.
function panelSwipe(panel, within, nodes, away, stay) {
  let s = null;
  panel.addEventListener("touchstart", (e) => {
    if (e.touches.length !== 1) return (s = null);
    const t = e.touches[0];
    if (within && t.clientX > within) return (s = null);
    // A view inside the panel follows its own swipe, not the panel's.
    const screen = panelLayer && panelLayer.screen;
    if (screen && screen !== panel && screen.contains(e.target)) return (s = null);
    s = { x: t.clientX, y: t.clientY, dx: 0, at: e.timeStamp, speed: 0, decided: false };
  }, { passive: true });
  panel.addEventListener("touchmove", (e) => {
    if (!s || e.touches.length !== 1) return;
    const t = e.touches[0];
    const dx = t.clientX - s.x;
    const dy = t.clientY - s.y;
    if (!s.decided) {
      if (Math.max(Math.abs(dx), Math.abs(dy)) < SWIPE_DECIDES) return;
      if (dx <= Math.abs(dy)) return (s = null);
      s.decided = true;
    }
    e.preventDefault();
    const elapsed = e.timeStamp - s.at;
    if (elapsed > 0) s.speed = (dx - s.dx) / elapsed;
    s.at = e.timeStamp;
    s.dx = Math.max(0, dx);
    for (const n of nodes()) n.style.transform = "translateX(" + s.dx + "px)";
  }, { passive: false });
  const end = (e) => {
    const done = s;
    s = null;
    if (!done || !done.decided || !panelLayer) return;
    const gone = e.type === "touchend" && (done.dx > panel.offsetWidth / 3 || (done.speed > SWIPE_FLICK && e.timeStamp - done.at < SWIPE_FLICK_MS));
    if (gone) away();
    else stay();
  };
  panel.addEventListener("touchend", end);
  panel.addEventListener("touchcancel", end);
}

let edgeFollowed = false;
function edgeSwipe() {
  if (edgeFollowed) return;
  edgeFollowed = true;
  document.addEventListener("touchstart", (e) => {
    edge = null;
    if (!state.views || panelLayer || state.menu || state.full || screenShown || e.touches.length !== 1) return;
    if (e.target && e.target.closest && e.target.closest("textarea, .tray, .full")) return;
    const t = e.touches[0];
    if (t.clientX < window.innerWidth - EDGE) return;
    edge = { x: t.clientX, y: t.clientY, dx: 0, at: e.timeStamp, speed: 0, decided: false, opening: null };
  }, { passive: true });
  document.addEventListener("touchmove", (e) => {
    if (!edge || e.touches.length !== 1) return;
    const t = e.touches[0];
    const dx = t.clientX - edge.x;
    const dy = t.clientY - edge.y;
    if (!edge.decided) {
      if (Math.max(Math.abs(dx), Math.abs(dy)) < SWIPE_DECIDES) return;
      if (-dx <= Math.abs(dy)) return (edge = null);
      edge.decided = true;
      edge.opening = panelLayerNode();
      edge.opening.panel.style.transform = "translateX(100%)";
      edge.opening.strip.style.opacity = "0";
      state.panel = { view: null, shown: null };
      panelLayer = edge.opening;
      drawPanel();
      document.body.append(edge.opening.layer);
    }
    e.preventDefault();
    const elapsed = e.timeStamp - edge.at;
    if (elapsed > 0) edge.speed = (dx - edge.dx) / elapsed;
    edge.at = e.timeStamp;
    edge.dx = Math.min(0, dx);
    const width = edge.opening.panel.offsetWidth || window.innerWidth;
    edge.opening.panel.style.transform = "translateX(" + Math.max(0, width + edge.dx) + "px)";
    edge.opening.strip.style.opacity = String(Math.min(1, -edge.dx / width));
  }, { passive: false });
  const end = (e) => {
    const done = edge;
    edge = null;
    if (!done || !done.decided) return;
    const width = done.opening.panel.offsetWidth || window.innerWidth;
    const opens = e.type === "touchend" && (-done.dx > width / 3 || (-done.speed > SWIPE_FLICK && e.timeStamp - done.at < SWIPE_FLICK_MS));
    if (opens) {
      buzz();
      openPanel(done.opening);
    } else {
      closePanel();
    }
  };
  document.addEventListener("touchend", end);
  document.addEventListener("touchcancel", end);
  // The phone's back with a view open goes back to the panel's list.
  window.addEventListener("popstate", () => {
    const then = unwinding;
    unwinding = null;
    if (then) then();
    else if (state.panel && state.panel.view) closeView();
  });
}

// The first time the app opens with the panel never opened, once.
function hintPanel() {
  if (!state.views || hinted()) return;
  hinted(true);
  toast("← Swipe from the right for mission control", false, true);
}

// ── The stream and Web Push ──

let streamed = null; // what the stream brought, until it is drawn: { live, fresh }
let hasHeard = false; // whether the stream open now has brought anything
const LISTEN_AGAIN_MS = 3000; // doubled with each try that fails
const LISTEN_AGAIN_MOST_MS = 60000;
let listenAgainIn = LISTEN_AGAIN_MS;
const REOPEN_MS = 1000; // before a stream that dropped is opened again

function stopListening() {
  if (line) {
    // Kept only for what it was to do, whose answers may yet come; a look is
    // asked again on the stream after it.
    const old = line;
    old.retired = true;
    line = null;
    for (const [number, one] of [...old.waiting]) if (one.isLook) forget(old, number).reject({ moved: true });
    if (!old.waiting.size) old.stream.close();
  }
  streamed = null;
}

const encoded = (value) => {
  const bytes = new TextEncoder().encode(JSON.stringify(value));
  return btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
};

// Opens the stream, with what is held already, so what the computer sends
// starts with only what changed since when it still knows.
function listen() {
  stopListening();
  hasHeard = false;
  const parts = follows();
  followed = JSON.stringify(parts);
  const last = holding.run ? { run: holding.run, change: holding.change, parts: partsHeld() } : null;
  const stream = new EventSource("/api/connect?hello=" + encoded({ parts, last }));
  const mine = (line = { stream, name: null, waiting: new Map(), follows: new Set(), posting: Promise.resolve(), retired: false });
  // Held for this stream alone from here: one it doesn't follow gets no
  // change, so a later one must have it whole.
  holdOnly(parts);
  stream.onmessage = (event) => {
    let data = null;
    try {
      data = JSON.parse(event.data);
    } catch (_) {
      return;
    }
    hear(mine, data);
  };
  stream.onerror = () => {
    // A stream is opened again here, never by the browser, which would say
    // it holds what it held as this one opened.
    const isGivenUp = stream.readyState === 2;
    stream.close();
    for (const number of [...mine.waiting.keys()]) lost(mine, number);
    if (line !== mine) return;
    // Said as reconnecting before offline.
    if (state.live) {
      state.reconnectingUntil = Date.now() + RECONNECTING_MS;
      setTimeout(() => betweenTouches(render), RECONNECTING_MS + 100);
    }
    state.live = false;
    // What it brought before is still the newest, but no longer live.
    if (streamed) streamed.live = false;
    mine.name = null;
    betweenTouches(render);
    if (isGivenUp) return listenAgain(mine);
    setTimeout(() => line === mine && listen(), hasHeard ? REOPEN_MS : LISTEN_AGAIN_MS);
  };
}

// What a stream brings: an answer goes to what asked at once, and the rest
// is held at once and drawn between touches.
function hear(on, data) {
  const messages = data.messages || [];
  for (const m of messages) if (m.type === "reply" || m.type === "outcome") answeredOn(on, m);
  if (line !== on) return;
  // A follow refused whole (a Claude just started, which the computer
  // hasn't seen run yet): a stream opened with it is sent it once it may be.
  if (messages.some((m) => m.type === "outcome" && m.outcome.type === "refused" && on.follows.has(m.request))) return listen();
  for (const m of messages) if (m.type === "question_gone") questionsGone.add(m.question);
  const news = messages.filter((m) => !["reply", "outcome", "question_gone"].includes(m.type));
  if (messages.length && !news.length) return;
  if (data.stream) {
    on.name = data.stream;
    // What shows changed as it opened.
    if (JSON.stringify(follows()) !== followed) followShown();
  }
  hasHeard = true;
  listenAgainIn = LISTEN_AGAIN_MS;
  const now = streamed || {};
  if (data.live !== undefined) now.live = data.live;
  if (data.build) now.build = data.build;
  if (data.screen !== undefined) now.screen = data.screen;
  for (const m of news) {
    now.live = true;
    if (m.type === "welcome") {
      // Another run numbers its changes afresh, and sends every part whole.
      if (m.run !== holding.run) holding = holdingNothing();
      holding.run = m.run;
      holding.views = m.views;
      now.fresh = true;
    } else if (m.type === "state") {
      m.parts.forEach(holdWhole);
      holding.change = Math.max(holding.change, m.change);
    } else if (m.type === "changed") {
      holdChange(m.to);
      holding.change = Math.max(holding.change, m.change);
    } else if (m.type === "version") {
      // The computer's server speaks another version until it takes up the
      // build serving this page.
      now.live = false;
    }
  }
  streamed = now;
  betweenTouches(takeStreamed);
}

// A stream the browser gave up on, which it does when the computer refuses
// it: opened again once the computer answers this phone, and the page
// started over, which says why, when it no longer does (unpaired, or taken
// off its list).
function listenAgain(gone) {
  setTimeout(async () => {
    if (line !== gone) return;
    const res = await fetch("/api/me", { credentials: "same-origin", headers: buildHeader() }).catch(() => null);
    const me = res && res.ok ? await res.json().catch(() => null) : null;
    if (line !== gone) return;
    const isTurnedAway = (res && res.status === 403) || (me && !me.paired);
    if (isTurnedAway) start();
    else if (me) listen();
    else listenAgain(gone);
  }, listenAgainIn);
  listenAgainIn = Math.min(listenAgainIn * 2, LISTEN_AGAIN_MOST_MS);
}

let isFresh = false; // the stream open now has said what is new, drawn once the tabs are held

function takeStreamed() {
  const data = streamed;
  streamed = null;
  if (!data) return;
  if (data.live !== undefined) state.live = data.live;
  if (state.live) state.lastHeard = Date.now();
  if (data.screen !== undefined) state.screen = data.screen;
  if (!state.screen) closeScreen();
  if (data.build && state.me && data.build !== state.me.build) serverBuildIs(data.build);
  if (data.fresh) isFresh = true;
  const isHeld = !!(holding.parts.tabs && holding.parts.panes);
  if (isHeld) drawHeld();
  if (starting) return isHeld || data.live === false ? starting(isHeld) : undefined;
  if (state.menu && state.menu.panel) staleMenu();
  else if (state.menu && state.menu.pane !== null && !state.tabs.some((t) => number(t) === state.menu.pane)) closeMenu();
  if (!state.views) closePanel();
  if (openOpened() || (isHeld && openWanted())) return readFresh(isHeld);
  render();
  drawPanel();
  reloadTabView(data.fresh);
  takeTurns();
  // The sheet follows its tab: its head, turn, card and options drawn again.
  drawSheet();
  readFresh(isHeld);
}

function readFresh(isHeld) {
  if (!isFresh || !isHeld || !state.live) return;
  isFresh = false;
  tabsRead();
}

// What is drawn, from what is held.
function drawHeld() {
  state.tabs = tabsFrom();
  state.views = viewsFrom();
  state.reminders = runs("remind");
  const after = current();
  // The prompt answered gone, or another in its place: its buttons are live again.
  if (state.sent) {
    const answered = state.tabs.find((t) => t.pane === state.sent.pane);
    if (!answered || !answered.prompt || promptKey(answered.prompt) !== state.sent.key) state.sent = null;
  }
  if (after && after.prompt) state.answered = null;
}

// iOS doesn't reopen the stream of a page that slept, so coming back to the
// app (or back online) closes it and opens it again at once, which brings
// what changed since, saying "Reconnecting" meanwhile rather than "offline".
const RECONNECTING_MS = 5000;

// `posted` is the tap a push's message named ({ tab, at }), for when the
// worker keeps none.
function reconnect(posted) {
  tabsFresh = false;
  wantTapped(posted);
  state.reconnectingUntil = Date.now() + RECONNECTING_MS;
  // What it last said is from before the page slept.
  state.live = false;
  render();
  setTimeout(() => betweenTouches(render), RECONNECTING_MS + 100);
  listen();
  askWorkerBuild().catch(() => {});
  readServerBuild();
}

// A push tapped while the page was frozen or closed: the service worker keeps
// its tab until the page says it took it, and the page asks for it as it
// starts or comes back, once the stream has brought the tabs since, never against
// the tabs it held while it slept. One tapped over a minute ago is left, so coming back later stays where it was; one for a tab since
// closed shows the drawer.
const TAPPED_MS = 60000;
let tookTapped = 0; // when the tapped push the page opened last was tapped
let tookTab = { tab: null, when: 0 }; // that push's tab, and when the page took it
let tabsFresh = false; // the tabs were read since the page started or came back
let pendingTap = null; // { posted }: a tapped push's tab to ask for once they are

function wantTapped(posted) {
  pendingTap = { posted: posted || (pendingTap && pendingTap.posted) };
  if (tabsFresh) tabsRead();
}

function tabsRead() {
  tabsFresh = true;
  if (!pendingTap) return;
  const { posted } = pendingTap;
  pendingTap = null;
  openTapped(posted);
}

// The worker's answer to `message`, on a port of its own; {} when it gives
// none in two seconds.
function askWorker(worker, message) {
  return new Promise((resolve) => {
    const channel = new MessageChannel();
    const done = (answer) => {
      clearTimeout(timer);
      channel.port1.close();
      resolve(answer || {});
    };
    const timer = setTimeout(done, 2000);
    channel.port1.onmessage = (event) => done(event.data);
    worker.postMessage(message, [channel.port2]);
  });
}

async function openTapped(posted) {
  const worker = navigator.serviceWorker && navigator.serviceWorker.controller;
  const kept = worker ? await askWorker(worker, { tapped: true }).catch(() => ({})) : {};
  // The tap a message, the address or a reload named when the worker kept
  // none (it couldn't, its answer was lost, or an older worker doesn't
  // answer).
  const tapped = kept.tab ? kept : posted || {};
  if (!tapped.tab) return;
  const tab = String(tapped.tab);
  // Taken off what the worker keeps only now, so an answer that came too late
  // leaves it for the next ask: that tap, or one for the same tab from
  // before it, which the page's own record of a tap stands for; told once a
  // worker controls the page when none does yet.
  tookUntold = { took: tapped.at, tab };
  tellWorkerTook();
  const isFresh = Date.now() - tapped.at <= TAPPED_MS;
  // The page's own record of a tap (its address, or one carried through a
  // reload) has a time of its own, so a tap for the tab the page took one
  // for, from before it took it, is that one again.
  const isTheTapTakenAgain = tab === tookTab.tab && tapped.at <= tookTab.when;
  const isOpenedAlready = tapped.at === tookTapped || isTheTapTakenAgain;
  // A tap that opens nothing leaves no address of the worker's behind to
  // open later, as the app comes back or reloads.
  const leaveAddress = () => {
    if (addressOf(location.hash) === tab && state.open !== tab) setAddress(state.open || "");
  };
  if (isOpenedAlready) return leaveAddress();
  tookTapped = tapped.at;
  tookTab = { tab, when: Date.now() };
  if (!isFresh) {
    leaveAddress();
    return reportTap(tab, !!kept.tab, "old");
  }
  if (state.tabs.some((t) => number(t) === tab)) {
    // A window opened for the push opened it from its address already.
    if (state.open !== tab) openTab(tab);
    reportTap(tab, !!kept.tab, "opened");
  } else {
    toDrawer();
    reportTap(tab, !!kept.tab, "drawer");
  }
}

// The address the page put there itself (the one it opened at, then each
// it wrote), and its history step put back to it with no view over it,
// marked as the page's own, so going back to it is never a tap.
const addressOf = (hash) => decodeURIComponent((hash || "").replace(/^#/, ""));
let ownAddress = typeof location === "undefined" ? "" : addressOf(location.hash);
let addressSeen = null; // { tab, at }: a tap's address, from when it was first seen
function setAddress(tab) {
  ownAddress = String(tab);
  addressSeen = null;
  history.replaceState({ own: true }, "", "#" + ownAddress);
}

// The tap the page took that the worker controlling it hasn't been told of.
let tookUntold = null; // { took, tab }
function tellWorkerTook() {
  const worker = navigator.serviceWorker && navigator.serviceWorker.controller;
  if (!worker || !tookUntold) return;
  worker.postMessage(tookUntold);
  tookUntold = null;
}

// The tab the address names when something other than the page put it
// there, which is the service worker sending it to a tapped push's tab, on
// a history step of its own (a step the page wrote, gone back to, is the
// page's). The time it was first seen stands for the tap's.
function addressTap() {
  const tab = addressOf(location.hash);
  const isPagesOwnStep = !!history.state && (!!history.state.own || !!history.state.view);
  if (!tab || isPagesOwnStep || tab === ownAddress || tab === (state.open || "")) return null;
  if (!addressSeen || addressSeen.tab !== tab) addressSeen = { tab, at: Date.now() };
  return addressSeen;
}

// A tap carried through a reload for a new build, in the page's session.
const CARRIED_TAP = "switchboard-carried-tap";
// With the tab open before it (`was`), which the page starts on, the tap
// opened only once its age is known.
function carryTap(tap) {
  try {
    if (tap) sessionStorage.setItem(CARRIED_TAP, JSON.stringify({ tab: String(tap.tab), at: tap.at, was: state.open || "" }));
  } catch (_) {
    // Without it, the address alone opens the tab.
  }
}

function takeCarriedTap() {
  try {
    const carried = JSON.parse(sessionStorage.getItem(CARRIED_TAP) || "null");
    sessionStorage.removeItem(CARRIED_TAP);
    if (!carried || !carried.tab) return null;
    return { tab: String(carried.tab), at: Number(carried.at) || Date.now(), was: String(carried.was || "") };
  } catch (_) {
    return null;
  }
}

// What a tapped push led to, told to the computer once for phone.log, as
// the page tells it the builds it runs: the tab, whether the worker kept
// the tap, the worker's build, and what the page did (opened the tab,
// showed the drawer since it isn't listed, left a tap over a minute old, or
// found no tab to open).
function reportTap(tab, kept, did) {
  const said = [["tab", tab], ["kept", kept ? "yes" : "no"], ["worker", workerBuild || "unknown"], ["did", did]]
    .map(([k, v]) => k + "=" + encodeURIComponent(v))
    .join("&");
  fetch("/api/me", { credentials: "same-origin", headers: { ...buildHeader(), "X-Switchboard-Tap": said }, keepalive: true }).catch(() => {});
}

// Back to the app: reconnected when paired, else started again when it
// couldn't reach the computer as it opened.
function cameBack() {
  if (document.visibilityState === "hidden") return;
  // A touch under way as the app was left may never have ended.
  touchSettled();
  // An update that failed (the computer out of reach as it was asked) is
  // tried again as the app comes back, but for a reload that brought the
  // old page back, which would only loop.
  if (failedFor !== reloadFailedFor) failedFor = null;
  reloadIfFree();
  // The tab the service worker sent the page to, for when its answer is lost.
  if (state.me && state.me.paired) reconnect(addressTap() || undefined);
  else if (state.unreached) reach();
}

document.addEventListener("visibilitychange", cameBack);
// The service worker sending a page that is showing to a tapped push's tab:
// the tabs read again first, as for its message.
window.addEventListener("hashchange", () => {
  const tap = addressTap();
  if (tap && document.visibilityState !== "hidden" && state.me && state.me.paired) reconnect(tap);
});
window.addEventListener("pageshow", (event) => {
  // A page shown the first time is the one start() is opening.
  if (event.persisted) cameBack();
});
window.addEventListener("online", cameBack);

async function offerPush() {
  if (!("serviceWorker" in navigator) || !("PushManager" in window)) return;
  const registration = await navigator.serviceWorker.register("/sw.js");
  navigator.serviceWorker.addEventListener("message", (event) => {
    // Read the tabs again first, since a page that slept holds old ones; the
    // tab is taken from what the worker keeps, so it opens once.
    // The tap's time is the worker's, so it matches what the worker keeps;
    // an older worker's message has none.
    const data = event.data || {};
    if (data.open) reconnect({ tab: String(data.open), at: data.at || Date.now() });
    // A push naming no tab opens the app as it was.
    else if (data.at) reportTap("", false, "nothing");
  });
  if (Notification.permission === "denied") return;
  const subscribe = async () => {
    const { key } = await api("/api/push/key");
    const raw = atob(key.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((key.length + 3) % 4));
    const bytes = Uint8Array.from(raw, (c) => c.charCodeAt(0));
    const sub =
      (await registration.pushManager.getSubscription()) ||
      (await registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: bytes }));
    await api("/api/push/subscribe", sub.toJSON());
  };
  if (Notification.permission === "granted") return subscribe().catch(() => {});
  // Asked only on a tap, as iOS requires for an installed app.
  askToNotify = el("button", { class: "big", onclick: async () => {
    askToNotify.remove();
    askToNotify = null;
    if ((await Notification.requestPermission()) === "granted") subscribe().catch(() => {});
  } }, "Notify me when a tab waits on me");
  if (!state.open) betweenTouches(render);
}

// While the computer is out of reach, one try at a time and one retry
// waiting: the app coming back meanwhile tries now rather than adding a loop.
let reaching = false;
let retry = null;

async function reach() {
  if (reaching) return;
  reaching = true;
  clearTimeout(retry);
  try {
    await start();
  } finally {
    reaching = false;
  }
}

// The computer no longer answers this phone: nothing draws over the page that
// says so, and the app coming back asks again.
function turnedAway() {
  state.me = null;
  state.unreached = true;
  stopListening();
  putAway();
}

// What shows over the app (a menu or sheet, the panel, a diagram whole),
// closed as the phone stops being answered, and what the computer sent
// forgotten, so no swipe brings it back.
function putAway() {
  holding = holdingNothing();
  state.wanted = null;
  state.tabs = [];
  state.views = null;
  if (state.menu) closeMenu();
  if (state.panel) closePanel();
  if (wholeShown) wholeShown.remove();
}

// Told, as the app starts, whether the stream brought the tabs, before
// anything of them is drawn; null once it has started.
let starting = null;

function firstTabs() {
  return new Promise((resolve) => {
    const done = (hasTabs) => {
      clearTimeout(timer);
      starting = null;
      resolve(hasTabs);
    };
    const timer = setTimeout(() => done(false), RECONNECTING_MS);
    starting = done;
    listen();
  });
}

async function start() {
  if (workerBuild === null) askWorkerBuild().catch(() => {});
  try {
    const res = await fetch("/api/me", { credentials: "same-origin", headers: buildHeader() });
    if (!res.ok) {
      turnedAway();
      return refused("Not for this device", "This page answers one person's devices alone.");
    }
    state.me = await res.json();
  } catch (_) {
    // Opened from the service worker's copy with the computer out of reach:
    // tried again as the app comes back, goes online, and every few seconds.
    state.unreached = true;
    refused("Offline", "Can't reach Switchboard: check that this phone and the computer are on your tailnet. Trying again…");
    clearTimeout(retry);
    retry = setTimeout(() => state.unreached && reach(), RECONNECTING_MS);
    return;
  }
  state.unreached = false;
  if (state.me.color) document.documentElement.style.setProperty("--computer", state.me.color);
  startedOn(state.me.build);
  if (!state.me.paired) {
    stopListening();
    putAway();
    if (state.me.revoked) return unpaired("This phone was unpaired");
    return pair();
  }
  tabsFresh = false;
  const hasTabs = await firstTabs();
  if (!state.me || !state.me.paired) return;
  const carried = takeCarriedTap();
  const wanted = carried ? carried.was : decodeURIComponent(location.hash.slice(1));
  if (wanted && state.tabs.some((t) => number(t) === wanted)) openTab(wanted);
  else {
    // With the computer's server down, opened once its tabs come.
    state.wanted = (!hasTabs && wanted) || null;
    render();
  }
  takeTurns();
  edgeSwipe();
  hintPanel();
  offerPush().catch(() => {});
  // Then a tapped push's tab, since a window opened for one may start at "/",
  // once the tabs are read: the worker's, else one carried through a reload.
  wantTapped(carried || undefined);
  readFresh(hasTabs);
  catchUp();
}

// The keyboard open, marked on the page so the screen leaves out the
// home-indicator inset the keyboard covers: iOS keeps safe-area-inset-bottom
// the same either way, so it is told by the visual viewport, which the
// keyboard shortens, against the window, which it leaves alone. While it is
// open, the page takes the visual viewport's top and height, so it ends at
// the keyboard's top; iOS scrolls the visual viewport as a field takes the
// focus, so its scroll moves the page too. A home-screen app on iOS 26
// draws under the status bar yet shows only a window of the screen less the
// status bar's height, cutting off the home indicator's inset below it
// (WebKit bug 301994), so there the page is marked clipped and leaves the
// inset out.
function followKeyboard() {
  const viewport = window.visualViewport;
  const keyboardOpen = Math.round(viewport.height) < window.innerHeight;
  const root = document.documentElement;
  // navigator.standalone is iOS's alone, so another system's home-screen
  // app, whose window is shorter than its screen for its own bars, keeps it.
  const standalone = typeof navigator !== "undefined" && navigator.standalone === true;
  const upright = window.innerHeight >= window.innerWidth;
  const screenHeight = standalone && (upright ? Math.max(screen.width, screen.height) : Math.min(screen.width, screen.height));
  root.classList.toggle("clipped", standalone && window.innerHeight < screenHeight);
  root.classList.toggle("keyboard", keyboardOpen);
  if (keyboardOpen) {
    root.style.setProperty("--viewport-top", viewport.offsetTop + "px");
    root.style.setProperty("--viewport-height", viewport.height + "px");
  } else {
    root.style.removeProperty("--viewport-top");
    root.style.removeProperty("--viewport-height");
  }
}
if (window.visualViewport) {
  window.visualViewport.addEventListener("resize", followKeyboard);
  window.visualViewport.addEventListener("scroll", followKeyboard);
  window.addEventListener("resize", followKeyboard);
  followKeyboard();
}

// Safari pinches to zoom with these whatever the viewport says.
for (const name of ["gesturestart", "gesturechange"]) {
  document.addEventListener(name, (event) => event.preventDefault(), { passive: false });
}

start();
