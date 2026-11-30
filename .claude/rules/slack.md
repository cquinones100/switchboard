---
paths:
  - "src/integrations/slack.rs"
  - "src/cmd/notify.rs"
  - "src/day/**"
  - "src/connector.rs"
  - "src/remote/**"
---

# Your Slack app and Claude's connectors

**Claude's connectors.** `src/connector.rs` is the one way to reach a Claude connector: a headless Haiku allowed only the one tool, the answer taken from the tool's own result, never from what Haiku writes. A connector that isn't connected fails with `not_connected` and a message naming `/mcp`, and every call records its service's state for the views, so a feature that is on says where it shows that its connector is missing (`connector_down`) rather than failing quietly. A call nobody waits on goes through `call_in_background`, which while its connector is down asks `claude mcp get` (no model) at most every 15 minutes instead of running Haiku again. A view that is on is always in mission control, and before what it reads from is set up it says what is missing and how to set it up. The Slack view reaches Slack through the connector, and directly, with a user token of your own (`src/day/slack_user.rs`, stored by `switchboard setup slack-user` as a secret and read only off the server's task), for the two things the connector can't do: your reminders and marking what you open read in Slack. With that token stored and Settings' `slack_token_reads` on, its reads (the look, threads, files, search everything's Slack results) go through Slack's Web API with it too (`src/day/slack_api.rs`), each falling back to the connector when Slack refuses it; with none, they go through the connector. With the same app's app-level token stored beside it (`switchboard setup slack-user`) and Settings' `slack_live` on, the server holds a Socket Mode connection for your app (`src/day/slack_live.rs`, on `src/integrations/slack_socket.rs`) and takes each message into the view as it is posted, the look then running only every 10 minutes as a catch-up once a message has come through it and on its schedule while the connection is down; those messages only fill the view and never control anything. Anything else it needs of Slack goes through the connector, and anything that changes your state in Slack is off by default or asks first.

**Your Slack app answers to one person.** Its bot token (`slack-relay-bot-token`) serves Slack photos, the lookup of a calendar attendee by address and `switchboard notify` (`src/cmd/notify.rs`), and `src/integrations/slack.rs`'s `refuse` holds what the bot may do, checked before each of its calls: read a member (`users.info`, `users.lookupByEmail`), open its DM with the owner `slack-relay.json` names (`conversations.open`) and post in that DM (`chat.postMessage`), and nothing else. The owner never comes from a message.
