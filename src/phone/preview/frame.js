// The phone preview's frame (src/phone/preview.rs): the app in an iframe at
// a phone's size, its safe-area insets set as the variables the preview's
// app.css reads in place of env(), a keyboard that shortens it, buttons
// that change the made-up tabs, and the app reloaded, on the same tab, as
// its files are saved. The keyboard opens as a field in the app takes the
// focus and closes as it lets go, as a phone's does, or by its switch.
// A stand-in for the service worker (the preview serves none) keeps a
// tapped push's tab, as sw.js's notificationclick does, for the buttons
// that tap a push with the app in the background.
"use strict";

// Each phone's screen in CSS pixels, its insets with the keyboard down, and
// its keyboard's height.
const PHONES = [
  { name: "iPhone SE", width: 375, height: 667, top: 20, bottom: 0, keys: 260, island: false },
  { name: "iPhone 16", width: 393, height: 852, top: 59, bottom: 34, keys: 336, island: true },
  { name: "iPhone 16 Pro Max", width: 440, height: 956, top: 62, bottom: 34, keys: 346, island: true },
];

const size = document.getElementById("size");
const keyboard = document.getElementById("keyboard");
const phone = document.getElementById("phone");
const frame = document.getElementById("app");
const keys = document.getElementById("keys");
const saidLine = document.getElementById("said");

// What this viewer chose last, a per-viewer convenience.
const chosen = JSON.parse(localStorage.getItem("phone-preview") || "{}");
PHONES.forEach((p, i) => size.append(new Option(p.name, String(i))));
size.value = String(PHONES.findIndex((p) => p.name === chosen.phone) >= 0 ? PHONES.findIndex((p) => p.name === chosen.phone) : 1);
keyboard.checked = !!chosen.keyboard;

const current = () => PHONES[Number(size.value)];

// The insets on the app's page: the keyboard covers the home indicator, so
// with it open the bottom inset is 0, as on a phone.
function insets() {
  const p = current();
  const doc = frame.contentDocument;
  if (!doc || !doc.documentElement) return;
  const root = doc.documentElement.style;
  root.setProperty("--safe-area-inset-top", p.top + "px");
  root.setProperty("--safe-area-inset-bottom", (keyboard.checked ? 0 : p.bottom) + "px");
  root.setProperty("--safe-area-inset-left", "0px");
  root.setProperty("--safe-area-inset-right", "0px");
}

function lay() {
  const p = current();
  phone.style.width = p.width + "px";
  phone.style.height = p.height + "px";
  frame.style.height = (keyboard.checked ? p.height - p.keys : p.height) + "px";
  keys.style.height = p.keys + "px";
  phone.classList.toggle("with-island", p.island);
  phone.classList.toggle("keyboard-open", keyboard.checked);
  phone.classList.toggle("with-indicator", p.bottom > 0);
  insets();
  localStorage.setItem("phone-preview", JSON.stringify({ phone: p.name, keyboard: keyboard.checked }));
}

size.addEventListener("change", lay);
keyboard.addEventListener("change", lay);
frame.addEventListener("load", () => {
  insets();
  followFocus();
  standInWorker();
});
lay();

// What a phone raises its keyboard for: a field you type into.
const typesIn = (node) =>
  !!node && (node.tagName === "TEXTAREA" || (node.tagName === "INPUT" && !["checkbox", "radio", "file", "button", "submit"].includes(node.type)));

function setKeyboard(open) {
  if (keyboard.checked === open) return;
  keyboard.checked = open;
  lay();
}

// The app's own page, from the same origin: a field taking the focus opens
// the keyboard, and the focus leaving every field closes it.
function followFocus() {
  const doc = frame.contentDocument;
  if (!doc) return;
  doc.addEventListener("focusin", (e) => { if (typesIn(e.target)) setKeyboard(true); });
  // Only the focus moving elsewhere in the app closes it: a click on the
  // frame's own switch takes the focus out of the app, and the switch decides.
  doc.addEventListener("focusout", (e) => {
    if (!typesIn(e.target) || typesIn(e.relatedTarget)) return;
    setTimeout(() => { if (doc.hasFocus() && !typesIn(doc.activeElement)) setKeyboard(false); });
  });
}

function say(text, failed) {
  saidLine.textContent = text;
  saidLine.classList.toggle("bad", !!failed);
}

for (const button of document.querySelectorAll("button[data-do]")) {
  button.addEventListener("click", async () => {
    try {
      const res = await fetch("/preview/" + button.dataset.do, { method: "POST" });
      const data = await res.json();
      say(data.said || data.error, !res.ok);
    } catch (e) {
      say("The preview isn't running", true);
    }
  });
}

// A saved file reloads the app where it is: its #<pane> keeps the tab open.
const reloads = new EventSource("/preview/reload");
reloads.onmessage = (event) => {
  frame.contentWindow.location.reload();
  say("Reloaded after " + (event.data || "a change"));
};

// ── A tapped push, as iOS delivers one to the app in the background ──
// The stand-in worker keeps the tap's tab until the page says it took it,
// answers its build as the computer's (as a worker that took up a new
// build does), and its message to the page is lost, as a frozen page's is.
let keptTap = null; // { tab, at }
const worker = {
  postMessage(data, ports) {
    const port = ports && ports[0];
    if (data.took) {
      const isTheTapTaken = !!keptTap && (keptTap.at === data.took || (keptTap.tab === data.tab && keptTap.at <= data.took));
      if (isTheTapTaken) keptTap = null;
    } else if (data.build && port) {
      answerBuild(port);
    } else if (data.tapped && port) {
      port.postMessage(keptTap || {});
    }
  },
};

async function answerBuild(port) {
  try {
    const me = await (await fetch("/api/me")).json();
    port.postMessage({ build: me.build });
  } catch (_) {
    port.postMessage({});
  }
}

// Put in as the page's controller, and the page told a worker took over, so
// it asks the stand-in its build.
function standInWorker() {
  const sw = frame.contentWindow.navigator.serviceWorker;
  if (!sw) return;
  Object.defineProperty(sw, "controller", { configurable: true, get: () => worker });
  // Asked for a new worker as the app updates itself, it takes over at once,
  // answering the computer's build from then on.
  const registration = {
    installing: null,
    waiting: null,
    active: worker,
    async update() {
      this.installing = {};
      setTimeout(() => sw.dispatchEvent(new Event("controllerchange")), 0);
    },
  };
  Object.defineProperty(sw, "getRegistration", { configurable: true, value: async () => registration });
  sw.dispatchEvent(new Event("controllerchange"));
}

// The page hidden or shown, as switching away from the app and back does.
function setHidden(hidden) {
  const doc = frame.contentDocument;
  Object.defineProperty(doc, "visibilityState", { configurable: true, get: () => (hidden ? "hidden" : "visible") });
  Object.defineProperty(doc, "hidden", { configurable: true, get: () => hidden });
  doc.dispatchEvent(new Event("visibilitychange"));
}

const settle = (ms) => new Promise((r) => setTimeout(r, ms));

// A push for a made-up tab other than the one open, tapped with the page in
// the background: hidden, then (with `newer`) a new build waiting, then
// sw.js's notificationclick (the tap kept, its message lost, the page sent
// to /#<tab>), then shown. What the page reported of it is said after.
async function tapInBackground(newer) {
  try {
    const { tabs } = await (await fetch("/api/tabs")).json();
    const open = decodeURIComponent(frame.contentWindow.location.hash.slice(1));
    const tab = tabs.map((t) => String(t.pane).replace(/^%/, "")).find((n) => n !== open);
    if (!tab) return say("No other tab to tap a push for", true);
    const before = (await (await fetch("/preview/taps")).json()).taps.length;
    setHidden(true);
    await settle(300);
    if (newer) await fetch("/preview/newer", { method: "POST" });
    keptTap = { tab, at: Date.now() };
    frame.contentWindow.location.hash = "#" + tab;
    setHidden(false);
    say("Tapped a push for tab " + tab + (newer ? ", a new build waiting" : ""));
    for (let i = 0; i < 20; i++) {
      await settle(250);
      const { taps } = await (await fetch("/preview/taps")).json();
      if (taps.length > before) return say(taps[taps.length - 1].replace(/^preview tapped a push for /, "Tapped "));
    }
    say("The page reported nothing of the tap", true);
  } catch (e) {
    say("The preview isn't running", true);
  }
}
document.getElementById("tap").addEventListener("click", () => tapInBackground(false));
document.getElementById("tap-newer").addEventListener("click", () => tapInBackground(true));
