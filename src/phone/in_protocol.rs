//! The core protocol (crates/protocol) holds all the phone is sent and asks
//! for today: each field of `watch` and of the server's answers, and each
//! request, has a place in it, or a line saying what replaces it.

use std::collections::BTreeSet;

use crate::covered::Covered::{self, Action, At, Instead};
use crate::covered::{check, json_keys, members};

fn keys_of(files: &[&str]) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for file in files {
        for key in json_keys(file) {
            assert!(all.insert(key.clone()), "{key} is in two files");
        }
    }
    all
}

#[test]
fn every_field_watch_sends_has_a_place() {
    let mut today = keys_of(&[
        "src/phone/serve.rs",
        "src/remote/drawer.rs",
        "src/remote/views.rs",
        "src/remote/tab_views.rs",
        "src/remote/tab_reads.rs",
        "src/phone/mission.rs",
        // What is put in each message of the stream, and what is pushed.
        "src/phone/build.rs",
        "src/phone/push.rs",
        "src/remote/serve.rs",
        "src/autopilot/serve.rs",
    ]);
    today.extend(members("src/remote/looks.rs", "Look"));
    check(&today, WATCHED);
}

#[test]
fn every_request_of_the_phones_and_its_answers_fields_have_a_place() {
    let web = include_str!("web.rs");
    let mut today: BTreeSet<String> = members("src/remote/protocol.rs", "Remote")
        .into_iter()
        .filter(|method| {
            let called = method.replace("Remote", "");
            web.contains(&format!("{called}("))
        })
        .collect();
    // The server's commands asked for by name, `watch` among them.
    let asked = regex::Regex::new(r#"\.ask\(&\["([a-z-]+)""#).unwrap();
    today.extend(asked.captures_iter(web).map(|c| c[1].to_string()));
    today.insert("watch".into());
    today.extend(json_keys("src/phone/web.rs"));
    for answer in ["How", "Opened", "Window", "PaneInfo", "TabStage"] {
        today.extend(members("src/remote/protocol.rs", answer));
    }
    for turns in ["Message", "Window"] {
        let fields = members("src/remote/turns.rs", turns);
        today.extend(fields.iter().map(|f| format!("turns::{f}")));
    }
    check(&today, ASKED);
}

/// A mark or a tone is covered by the state it stands for, from which each
/// frontend picks its own.
const WATCHED: &[(&str, Covered)] = &[
    // A Claude pane's screen, as `claude-screen` reads it.
    (
        "screen.bg",
        Instead("the frontend's own background, which `Color::Default` names"),
    ),
    (
        "screen.fg",
        Instead("the frontend's own text, which `Color::Default` names"),
    ),
    (
        "screen.now",
        Instead("nothing yet: `Input` carries no time it is given up by"),
    ),
    ("with_build.build", Instead(PAGE)),
    ("send.payload.title", At("Notification.title")),
    ("send.payload.body", At("Notification.text")),
    ("send.payload.tab", At("Notification.tab")),
    ("authorization.claims.aud", Instead(PUSH_SERVICE)),
    ("authorization.claims.exp", Instead(PUSH_SERVICE)),
    ("authorization.claims.sub", Instead(PUSH_SERVICE)),
    ("Look.at", At("Shown.at")),
    ("Look.before_after", At("Shown.before_after")),
    ("Look.images", At("Shown.pictures")),
    ("Look.titles", At("Picture.title")),
    ("autopilot_json.run", At("ViewHolds.Autopilot.run")),
    ("board.away", At("AutopilotRun.away")),
    (
        "board.columns",
        Instead("the counts of the view's own groups (`View.groups`)"),
    ),
    ("board.eta", At("AutopilotRun.done_by")),
    ("board.held", At("AutopilotRun.held")),
    ("board.landedToday", At("AutopilotRun.landed_today")),
    ("board.limit", At("AutopilotRun.spend_limit")),
    (
        "board.limited",
        Instead("`AutopilotRun.spent` having reached `spend_limit`"),
    ),
    ("board.note", At("AutopilotRun.note")),
    (
        "board.on",
        Instead("`ViewHolds.Autopilot` with no run while it is off"),
    ),
    ("board.paused", At("AutopilotRun.paused")),
    ("board.pausedAt", At("AutopilotRun.paused_at")),
    ("board.said", At("AutopilotRun.said")),
    ("board.slots", At("AutopilotRun.tabs_at_once")),
    ("board.spent", At("AutopilotRun.spent")),
    ("board.tabs", At("AutopilotRun.tabs")),
    ("board.tabs.column", At("AutopilotTab.group")),
    ("board.tabs.index", At("Tab.number")),
    ("board.tabs.started", At("AutopilotTab.started")),
    ("board.tabs.tab", At("AutopilotTab.tab")),
    ("board.weekly", At("AutopilotRun.weekly")),
    ("board.weekly.limit", At("WeeklyLimit.limit")),
    ("board.weekly.resetsAt", At("WeeklyLimit.resets_at")),
    ("board.weekly.used", At("WeeklyLimit.used")),
    (
        "chip.text",
        Instead(
            "the words a frontend has for the state the chip stands for (`Pr.state`, `Pr.review`, `Pr.in_merge_queue`), or `Ticket.line`",
        ),
    ),
    (
        "chip.tone",
        Instead("the look a frontend gives that state, or `Ticket.state`"),
    ),
    ("dialog_json.dialog", At("Prompt.before_session")),
    ("doing_json.arg", At("Doing.argument")),
    ("doing_json.since", At("Doing.since")),
    ("doing_json.tool", At("Doing.tool")),
    ("fields.v.group", At("Group.name")),
    ("fields.v.group_tone", At("Group.key")),
    ("fields.v.mark", At("Tab.badge")),
    (
        "fields.v.needs",
        Instead("the tab's group being `needs` or `flagged` (`Group.key`)"),
    ),
    ("fields.v.pinned", At("Tab.flagged")),
    ("fields.v.remind", At("Tab.reminder")),
    ("fields.v.remind.at", At("Reminder.at")),
    ("fields.v.remind.due", At("Reminder.due")),
    ("fields.v.remind.note", At("Reminder.note")),
    ("fields.v.since", At("Tab.since")),
    ("fields.v.spins", At("Tab.badge")),
    ("fields.v.stage", At("Tab.group")),
    ("fields.v.state", At("Tab.claude")),
    ("fields.v.tone", At("Tab.badge")),
    ("fields.v.words", At("Tab.says")),
    (
        "from_lookups.held",
        Instead("`Read.at`, the time of what is given, whichever read it came from"),
    ),
    ("from_lookups.read_at", At("Read.at")),
    ("item_json.detail", At("Item.detail")),
    ("item_json.id", At("Item.id")),
    ("item_json.mark", At("Item.state")),
    ("item_json.options", At("Item.offers")),
    ("item_json.time", At("Item.time")),
    ("item_json.title", At("Item.title")),
    ("item_json.tone", At("Item.state")),
    ("json.failed", At("Read.failed")),
    ("json.read_at", At("Read.at")),
    ("json.reading", At("Read.reading")),
    ("note_json.body", At("WholeNote.text")),
    ("note_json.heading", At("Note.title")),
    ("note_json.title", At("Note.title")),
    ("option_json.ask", At("Question.words")),
    ("option_json.copy", At("Done.copy")),
    ("option_json.go", At("Done.go")),
    ("option_json.open", At("Done.open")),
    ("option_json.pilot", Action("pause-autopilot")),
    ("option_json.v.label", At("Offer.action")),
    ("option_json.v.shown", At("Offer.words")),
    ("pr_json.body", At("WholePr.text")),
    ("pr_json.checks", At("WholePr.checks")),
    ("pr_json.checks.rows", At("WholePr.checks")),
    ("pr_json.checks.said", At("Pr.checks")),
    ("pr_json.checks.tone", At("Pr.checks")),
    ("pr_json.chips", At("Pr.state")),
    ("pr_json.heading", At("Pr.id")),
    ("pr_json.mark", At("Check.state")),
    ("pr_json.name", At("Check.name")),
    ("pr_json.number", At("Pr.id")),
    ("pr_json.rows.mark", At("Check.state")),
    ("pr_json.rows.name", At("Check.name")),
    ("pr_json.rows.tone", At("Check.state")),
    ("pr_json.title", At("Pr.title")),
    ("pr_json.tone", At("Check.state")),
    ("pr_json.url", At("Pr.url")),
    ("prompt_json.cursor", At("Prompt.on")),
    ("prompt_json.free", At("Prompt.words")),
    ("prompt_json.id", At("Prompt.id")),
    ("prompt_json.multi", At("Prompt.several")),
    ("prompt_json.options", At("Prompt.options")),
    ("prompt_json.options.checked", At("PromptOption.ticked")),
    ("prompt_json.options.detail", At("PromptOption.detail")),
    ("prompt_json.options.label", At("PromptOption.words")),
    ("prompt_json.options.n", At("PromptOption.number")),
    ("prompt_json.question", At("Prompt.question")),
    ("prompt_json.review", At("Prompt.answers")),
    ("prompt_json.review.answer", At("Given.answer")),
    ("prompt_json.review.question", At("Given.question")),
    ("prompt_json.review.step", At("Given.step")),
    ("prompt_json.shown", At("Prompt.showing")),
    ("prompt_json.steps", At("Prompt.steps")),
    ("prompt_json.steps.answered", At("Step.answered")),
    ("prompt_json.steps.name", At("Step.name")),
    ("prompt_json.steps.submit", At("Step.submits")),
    ("remind_times.clock", At("Choice.detail")),
    ("remind_times.label", At("Choice.words")),
    (
        "row.kind",
        Instead("which of `Tab.pr`, `Tab.ticket` and `Tab.note` it is"),
    ),
    (
        "row.line",
        Instead("the line of the `Pr`, `Ticket` or `Note`"),
    ),
    (
        "row.mark",
        Instead("the state of the `Pr`, `Ticket` or `Note`"),
    ),
    (
        "row.title",
        Instead("the title of the `Pr`, `Ticket` or `Note`"),
    ),
    (
        "row.tone",
        Instead("the state of the `Pr`, `Ticket` or `Note`"),
    ),
    (
        "snapshot.remind_times",
        Instead("the choices of the `remind` action's `when` (`Offer.choices`)"),
    ),
    (
        "snapshot.reminders",
        Instead("whether the `remind` action is offered"),
    ),
    (
        "snapshot.screen",
        Instead("whether a Claude pane's `Grid` and `Input` for it are offered"),
    ),
    ("snapshot.tab_view_reads", At("Read.at")),
    ("snapshot.tabs", At("Holds.Tabs.tabs")),
    ("snapshot.tabs.tab.address", At("Pane.address")),
    ("snapshot.tabs.tab.branch", At("Tab.branch")),
    ("snapshot.tabs.tab.doing", At("Tab.doing")),
    ("snapshot.tabs.tab.index", At("Tab.number")),
    ("snapshot.tabs.tab.looks", At("Pane.shown")),
    ("snapshot.tabs.tab.name", At("Tab.name")),
    ("snapshot.tabs.tab.pane", At("Pane.runs_claude")),
    ("snapshot.tabs.tab.prompt", At("Pane.prompt")),
    ("snapshot.tabs.tab.repo", At("Tab.repository")),
    (
        "snapshot.tabs.tab.stoppable",
        Instead("whether the `stop` action is allowed on the pane (`Offer.allowed`)"),
    ),
    ("snapshot.tabs.tab.tab", At("Tab.id")),
    (
        "snapshot.tabs.tab.tab_views",
        Instead("`Tab.pr`, `Tab.ticket` and `Tab.note`"),
    ),
    ("snapshot.tabs.tab.transcript", At("Conversation.file")),
    ("snapshot.tabs.tab.turn", At("Tab.last_turn")),
    (
        "snapshot.tabs.tab.unread",
        Instead("the pane's `Grid`, which shows what no `Pane.prompt` reads"),
    ),
    ("snapshot.tabs.tab.turn.at", At("Turn.at")),
    ("snapshot.tabs.tab.turn.prompt", At("Turn.prompt")),
    ("snapshot.tabs.tab.turn.reply", At("Turn.reply")),
    ("snapshot.tabs.tab.wait", At("Tab.waits_on")),
    ("snapshot.views", At("Holds.Views")),
    ("tab_read.again", At("Pr.read")),
    ("ticket_json.body", At("WholeTicket.text")),
    ("ticket_json.chips", At("Ticket.state")),
    ("ticket_json.heading", At("Ticket.id")),
    (
        "ticket_json.read",
        Instead("`WholeTicket.text` being there"),
    ),
    ("ticket_json.title", At("Ticket.title")),
    ("ticket_json.url", At("Ticket.url")),
    ("usage_json.acts", At("View.offers")),
    ("usage_json.empty", At("Standing.Empty")),
    ("usage_json.error", At("Standing.Failed")),
    ("usage_json.groups", At("View.groups")),
    ("usage_json.key", At("View.id")),
    ("usage_json.line", At("View.line")),
    ("usage_json.loaded", At("Standing.Loaded")),
    ("usage_json.mark", At("View.state")),
    ("usage_json.needs", At("View.needs_you")),
    ("usage_json.setup", At("Standing.NeedsSetup")),
    ("usage_json.title", At("View.title")),
    ("usage_json.tone", At("View.state")),
    ("usage_json.usage", At("ViewHolds.Usage")),
    ("usage_json.usage.limits", At("Usage.limits")),
    ("usage_json.usage.limits.key", At("Limit.key")),
    ("usage_json.usage.limits.name", At("Limit.name")),
    (
        "usage_json.usage.limits.over",
        Instead("`Limit.pace` being past 100"),
    ),
    ("usage_json.usage.limits.pace", At("Limit.pace")),
    ("usage_json.usage.limits.resets", At("Limit.resets_at")),
    ("usage_json.usage.limits.tone", At("Limit.state")),
    ("usage_json.usage.limits.used", At("Limit.used")),
    ("usage_json.usage.tabs", At("Usage.tabs")),
    ("usage_json.usage.tabs.index", At("Spender.number")),
    ("usage_json.usage.tabs.name", At("Spender.name")),
    ("usage_json.usage.tabs.pane", At("Spender.tab")),
    ("usage_json.usage.tabs.spent", At("Spender.spent")),
    ("usage_json.usage.today", At("Usage.spent_today")),
    ("usage_json.usage.week", At("Usage.spent_this_week")),
    ("view_json.acts", At("View.offers")),
    ("view_json.empty", At("Standing.Empty")),
    ("view_json.error", At("Standing.Failed")),
    ("view_json.groups", At("View.groups")),
    ("view_json.groups.items", At("ItemGroup.items")),
    ("view_json.groups.title", At("ItemGroup.title")),
    ("view_json.key", At("View.id")),
    ("view_json.line", At("View.line")),
    ("view_json.loaded", At("Standing.Loaded")),
    ("view_json.mark", At("View.state")),
    ("view_json.needs", At("View.needs_you")),
    ("view_json.setup", At("Standing.NeedsSetup")),
    ("view_json.title", At("View.title")),
    ("view_json.tone", At("View.state")),
];

/// Of the page's own server (src/phone/web.rs), which answers it without
/// asking the workspace's: the devices paired, the page's build, Web Push.
const PAGE: &str = "the page's own server, which stays between the phone and the workspace";
const PUSH_SERVICE: &str = "nothing: said to the push service, never to the phone";
const CONNECTED: &str = "the connection itself, up or not";

const ASKED: &[(&str, Covered)] = &[
    ("answer.error", At("Outcome.Refused.why")),
    ("ask.said", At("Done.say")),
    ("asked.error", At("Outcome.Refused.why")),
    ("no_claude.error", At("Outcome.Refused.why")),
    ("message.error", At("Outcome.Refused.why")),
    ("pair_look.state", At("Job.end")),
    ("follow.live", Instead(CONNECTED)),
    ("follow_once.live", Instead(CONNECTED)),
    ("serve.live", Instead(CONNECTED)),
    ("serve.tabs", At("Holds.Tabs.tabs")),
    ("disconnect.error", Instead(PAGE)),
    ("disconnect.said", Instead(PAGE)),
    ("me.build", Instead(PAGE)),
    ("me.color", Instead(PAGE)),
    ("me.computer", Instead(PAGE)),
    ("me.device", Instead(PAGE)),
    ("me.paired", Instead(PAGE)),
    ("me.revoked", Instead(PAGE)),
    ("pair_start.code", Instead(PAGE)),
    ("pair_start.expires", Instead(PAGE)),
    ("push_key.key", Instead(PAGE)),
    ("refuse.error", Instead(PAGE)),
    ("subscribe.error", Instead(PAGE)),
    ("subscribe.ok", Instead(PAGE)),
    (
        "How.after_draft",
        Instead("nothing: only the retired Slack relay asked for it"),
    ),
    ("How.dialog", At("Prompt.before_session")),
    ("How.expect", At("Target.Prompt")),
    (
        "How.from",
        Instead("the connection itself, which `Hello.frontend` names"),
    ),
    ("How.step", Action("step")),
    ("Opened.pane", At("Go.Pane")),
    ("Opened.said", At("Done.say")),
    ("Opened.tab", At("Go.Tab")),
    ("PaneInfo.active", Instead("the frontend's own focus")),
    ("PaneInfo.address", At("Pane.address")),
    ("PaneInfo.claude", At("Pane.runs_claude")),
    ("PaneInfo.command", At("Pane.program")),
    ("PaneInfo.cwd", At("Pane.directory")),
    ("PaneInfo.id", At("Pane.id")),
    ("PaneInfo.phase", At("Tab.says")),
    (
        "PaneInfo.pid",
        Instead("nothing: a pane's id is never another's while the server runs"),
    ),
    ("PaneInfo.since", At("Tab.since")),
    ("PaneInfo.state", At("Tab.claude")),
    ("PaneInfo.transcript", At("Conversation.file")),
    ("Remote.answer", Action("answer")),
    ("Remote.close", Action("close-tab")),
    ("Remote.mark_seen", Action("mark-seen")),
    ("Remote.message", Action("message")),
    ("Remote.open_claude", Action("new-claude")),
    ("Remote.pin", Action("flag")),
    ("Remote.keys", At("FrontendMessage.Input")),
    ("Remote.places", At("Wanted.Offers")),
    ("Remote.remind", Action("remind")),
    ("Remote.screen", At("Change.Grid")),
    ("Remote.stop", Action("stop")),
    ("Remote.tab_view", At("Wanted.Pr")),
    ("Remote.tab_view_again", Action("read-again")),
    ("Remote.view_option", At("Target.Item")),
    ("TabStage.key", At("Group.key")),
    ("TabStage.place", At("Tab.place")),
    ("TabStage.rank", At("Holds.Tabs.groups")),
    ("TabStage.title", At("Group.name")),
    ("Window.autopilot", At("AutopilotRun.tabs")),
    (
        "Window.focused",
        Instead("the frontend's own tab in front, which `Looking` says"),
    ),
    ("Window.id", At("Tab.id")),
    ("Window.index", At("Tab.number")),
    ("Window.loop_tab", At("Tab.badge")),
    ("Window.name", At("Tab.name")),
    (
        "Window.own_name",
        Instead("`Tab.name`: the server alone makes a tab's name"),
    ),
    ("Window.panes", At("Tab.panes")),
    ("Window.pr", At("Tab.pr")),
    ("Window.recorded", At("Pane.runs_claude")),
    ("Window.remind_at", At("Reminder.at")),
    ("Window.stage", At("Tab.group")),
    ("image.error", At("Reply.Refused.why")),
    ("image.id", At("Reply.Kept.picture")),
    ("open_place.pane", At("Go.Pane")),
    ("open_place.said", At("Done.say")),
    ("phone-pair", Action("pair-phone")),
    ("places_json.places", At("Offer.choices")),
    ("turns::Message.at", At("Said.at")),
    ("turns::Message.from", At("Who.Tab")),
    ("turns::Message.images", At("Said.pictures")),
    ("turns::Message.offset", At("Said.place")),
    ("turns::Message.queued", At("Said.queued")),
    ("turns::Message.text", At("Said.text")),
    ("turns::Message.titles", At("Picture.title")),
    ("turns::Message.who", At("Said.who")),
    ("turns::Window.earlier", At("Conversation.earlier")),
    ("turns::Window.from", At("Conversation.from")),
    ("turns::Window.messages", At("Conversation.messages")),
    ("turns_of.conversation", At("Conversation.id")),
    ("turns_of.earlier", At("Reply.Earlier.earlier")),
    ("turns_of.from", At("Reply.Earlier.from")),
    ("turns_of.messages", At("Reply.Earlier.messages")),
    ("turns_of.messages.from", At("Who.Tab.name")),
    ("turns_of.messages.tab", At("Who.Tab.tab")),
    ("watch", At("FrontendMessage.Follow")),
];
