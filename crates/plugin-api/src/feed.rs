//! What a feed gives: the items of one of its views, and, optionally, the
//! view's title, how many of them the sidebar shows and how often to ask
//! again.
//!
//! A feed in the workspace's process (the built-in `github`) hands a `Feed`
//! back from `Plugin::feed`. One that runs as an executable of its own is
//! given its options as JSON on stdin, with the protocol it is spoken to in
//! `SWITCHBOARD_PLUGIN_PROTOCOL`, and prints its feed on stdout, which
//! `read` takes: a `Message` of a `Feed`, or, as an executable written
//! before the protocol was, a list of items or an object with `items`:
//!
//! ```json
//! { "title": "Deploys", "items": [
//!   { "id": "1", "title": "api", "detail": "rolling out", "state": "active",
//!     "url": "https://…", "time": 1762400000000 } ] }
//! ```
//!
//! An item's fields are read as JavaScript would have them, since the
//! first feeds were Node modules: an ID or title that is a number is its
//! digits, an item without a title is left out, an item without an ID is
//! named by its link or its place, and only a web link opens.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sdk::js_string;
use crate::{Message, Refused};

/// The environment variable an executable feed is told the protocol in.
pub const PROTOCOL_ENV: &str = "SWITCHBOARD_PLUGIN_PROTOCOL";

/// What a feed gives for one view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// How many items the sidebar shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<usize>,
    #[serde(
        default,
        rename = "intervalSeconds",
        skip_serializing_if = "Option::is_none"
    )]
    pub interval_seconds: Option<u64>,
}

/// One item of a feed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub state: State,
    /// The web link Enter opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// When it happened, in milliseconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<i64>,
    /// Whatever else the feed says of it, kept with it.
    #[serde(default)]
    pub data: Value,
}

/// Whether an item needs you.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Attention,
    Active,
    #[default]
    Idle,
}

/// An executable feed's output read as its feed: a `Message` of a `Feed`,
/// refused when it is of a newer protocol, or a feed as one written before
/// the protocol printed it.
pub fn read(stdout: &str) -> Result<Feed, Refused> {
    let value: Value = serde_json::from_str(stdout.trim())
        .map_err(|e| Refused::Unreadable(format!("its output isn't JSON: {e}")))?;
    if value.get("protocol").is_some() && value.get("body").is_some() {
        Message::<Value>::read(stdout)?;
        return of(&value["body"]);
    }
    of(&value)
}

/// A feed from its JSON, each item read as `item_of` reads it.
fn of(value: &Value) -> Result<Feed, Refused> {
    let (list, rest) = match value {
        Value::Array(list) => (list, None),
        Value::Object(map) => (
            map.get("items")
                .and_then(Value::as_array)
                .ok_or_else(|| Refused::Unreadable("its output has no \"items\" list".into()))?,
            Some(map),
        ),
        _ => {
            return Err(Refused::Unreadable(
                "its output is neither a list nor an object".into(),
            ));
        }
    };
    let field = |key: &str| rest.and_then(|m| m.get(key));
    Ok(Feed {
        items: list
            .iter()
            .enumerate()
            .filter_map(|(i, v)| item_of(v, i))
            .collect(),
        title: field("title").and_then(Value::as_str).map(str::to_string),
        sidebar: field("sidebar").and_then(Value::as_u64).map(|s| s as usize),
        interval_seconds: field("intervalSeconds").and_then(Value::as_u64),
    })
}

/// One item as a feed prints it, `at` its place in the list.
pub fn item_of(v: &Value, at: usize) -> Option<Item> {
    let title = js_string(v.get("title")?);
    let id = match v.get("id") {
        Some(Value::Null) | None => v
            .get("url")
            .and_then(Value::as_str)
            .map_or_else(|| format!("{at}"), str::to_string),
        Some(id) => js_string(id),
    };
    let state = match v.get("state").and_then(Value::as_str) {
        Some("attention") => State::Attention,
        Some("active") => State::Active,
        _ => State::Idle,
    };
    Some(Item {
        id,
        title,
        detail: v
            .get("detail")
            .filter(|d| !d.is_null())
            .map(js_string)
            .unwrap_or_default(),
        state,
        url: v
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .map(str::to_string),
        time: v
            .get("time")
            .and_then(Value::as_f64)
            .filter(|t| t.is_finite())
            .map(|t| t as i64),
        data: v.clone(),
    })
}

/// A feed as an executable of this protocol prints it.
pub fn write(feed: Feed) -> String {
    Message::new(serde_json::to_value(feed).unwrap_or_default()).write()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PROTOCOL_VERSION;

    #[test]
    fn output_is_a_message_a_list_or_an_object_with_items() {
        let out = read(r#"[{"title":"a","time":5,"url":"file:///x"},{"no":"title"}]"#).unwrap();
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0].id, "file:///x");
        assert_eq!(out.items[0].time, Some(5));
        assert_eq!(out.items[0].url, None, "only a web link opens");
        assert!(read("{}").is_err());
        assert!(read("nope").is_err());

        let feed = Feed {
            items: vec![Item {
                id: "1".into(),
                title: "api".into(),
                state: State::Active,
                url: Some("https://example.com/1".into()),
                ..Item::default()
            }],
            title: Some("Deploys".into()),
            sidebar: Some(2),
            interval_seconds: Some(60),
        };
        let back = read(&write(feed.clone())).unwrap();
        assert_eq!(back.title, feed.title);
        assert_eq!(back.sidebar, Some(2));
        assert_eq!(back.interval_seconds, Some(60));
        assert_eq!(back.items[0].url, feed.items[0].url);
        assert_eq!(back.items[0].state, State::Active);

        let newer = format!(
            r#"{{"protocol":{},"body":{{"items":[]}}}}"#,
            PROTOCOL_VERSION + 1
        );
        assert!(matches!(read(&newer), Err(Refused::Newer { .. })));
    }

    #[test]
    fn an_item_reads_as_javascript_would_have_it() {
        let item = item_of(
            &serde_json::json!({"id": 7, "title": 1.5, "detail": null, "state": "attention"}),
            0,
        )
        .unwrap();
        assert_eq!((item.id.as_str(), item.title.as_str()), ("7", "1.5"));
        assert_eq!(item.detail, "");
        assert_eq!(item.state, State::Attention);
        assert_eq!(
            item_of(&serde_json::json!({"title": "x"}), 3).unwrap().id,
            "3"
        );
    }
}
