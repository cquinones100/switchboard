//! The services of a test's own on 127.0.0.1, strict as the real ones: the
//! demo's services (src/demo/services.rs), which `switchboard demo` serves
//! its made-up data through, so the tests and the demo share one copy.

pub use switchboard::demo::services::*;

/// Your Slack app, as `switchboard notify` finds it: its owner in
/// slack-relay.json under the test's home, and a stand-in Slack answering
/// its bot's token, which a command reaches through `env`.
pub struct SlackApp {
    pub fake: Fake,
}

impl SlackApp {
    pub const TOKEN: &str = "xoxb-test";
    pub const OWNER: &str = "U0OWNER";
    pub const DM: &str = "D0OWNER";

    pub fn new(home: &std::path::Path) -> SlackApp {
        let config = home.join(".config/switchboard");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("slack-relay.json"),
            serde_json::json!({ "owner": SlackApp::OWNER }).to_string(),
        )
        .unwrap();
        let fake = Fake::start(
            Service::Slack {
                token: SlackApp::TOKEN.into(),
            },
            |request| {
                let body = match request.path() {
                    "/api/conversations.open" => {
                        serde_json::json!({ "ok": true, "channel": { "id": SlackApp::DM } })
                    }
                    "/api/chat.postMessage" => serde_json::json!({ "ok": true, "ts": "1.2" }),
                    _ => return None,
                };
                Some(Reply::json(200, body))
            },
        );
        SlackApp { fake }
    }

    /// The variables that point a command at the stand-in, with the token.
    pub fn env(&self) -> [(&'static str, String); 2] {
        [
            ("SWITCHBOARD_SLACK_API", format!("{}/api", self.fake.url)),
            ("SWITCHBOARD_SLACK_BOT_TOKEN", SlackApp::TOKEN.into()),
        ]
    }

    /// What the bot posted, each as its channel and text.
    pub fn posted(&self) -> Vec<(String, String)> {
        self.fake
            .seen()
            .iter()
            .filter(|r| r.path() == "/api/chat.postMessage")
            .map(|r| {
                let text = r.text();
                let form: std::collections::HashMap<String, String> =
                    url::form_urlencoded::parse(text.as_bytes())
                        .into_owned()
                        .collect();
                let get = |k: &str| form.get(k).cloned().unwrap_or_default();
                (get("channel"), get("text"))
            })
            .collect()
    }
}
