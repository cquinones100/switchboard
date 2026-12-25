//! The Inbox view as a frontend lists it: its notifications by the day they
//! came, as its board in a terminal groups them, each with who did what on
//! its ticket (`News`), and the newest commit naming that ticket, which the
//! sources found with local git (`Sources::inbox_links`).

use std::collections::HashMap;

use jiff::tz::TimeZone;
use serde_json::Value;
use switchboard_protocol::state as is;

use crate::items::Item;
use crate::mission::history;
use crate::mission::inbox_view::{day_label, day_of};
use crate::mission::views::View;
use crate::sources::inbox::Commit;

fn news_of(item: &Item, links: &HashMap<String, Commit>) -> is::News {
    let words = |of: &str| {
        let words = item.data[of].as_str().filter(|w| !w.is_empty());
        words.map(str::to_string)
    };
    let landed = item.data["ticket"].as_str().and_then(|t| links.get(t));
    is::News {
        by: words("actor").unwrap_or_else(|| "Someone".into()),
        did: match item.data.get("kind").and_then(Value::as_str) {
            Some("needs") => is::Did::Assigned,
            Some("comment") => is::Did::Commented,
            _ => is::Did::Mentioned,
        },
        said: words("said"),
        comment: words("comment"),
        landed: landed.map(|c| is::LandedCommit {
            hash: c.hash.clone(),
            subject: c.subject.clone(),
            at: c.at * 1000,
            files: c.files.clone(),
        }),
    }
}

/// Gives the view's items their news, and its groups their days.
pub(super) fn tell(
    seen: &mut is::View,
    view: &View,
    links: &HashMap<String, Commit>,
    now_ms: i64,
    tz: &TimeZone,
) {
    let held: HashMap<String, &Item> = view
        .data
        .items
        .iter()
        .map(|item| (history::own_id(item), item))
        .collect();
    let today = jiff::Timestamp::from_millisecond(now_ms)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone())
        .date();
    let mut days: Vec<is::ItemGroup> = Vec::new();
    for mut told in seen.groups.drain(..).flat_map(|g| g.items) {
        let item = held.get(&told.id.0);
        told.news = item.map(|item| news_of(item, links));
        let day = item.and_then(|item| day_of(item, tz));
        let title = day.map_or("Earlier".into(), |day| day_label(day, today));
        match days.last_mut().filter(|last| last.title == title) {
            Some(last) => last.items.push(told),
            None => days.push(is::ItemGroup {
                title,
                heading: None,
                item: None,
                is_folded: false,
                items: vec![told],
            }),
        }
    }
    let unread: usize = days.iter().map(|day| day.items.len()).sum();
    if unread > 0 {
        seen.line = format!("Linear · {unread} unread");
    }
    seen.groups = days;
}

#[cfg(test)]
mod tests {
    use super::super::limits::Audience;
    use super::super::views::view_of;
    use super::*;
    use crate::items::ViewData;
    use serde_json::json;

    const NOW: &str = "2026-10-29T12:00:00Z";

    fn sent(nodes: &[Value]) -> is::View {
        let now = NOW.parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let view = View {
            id: crate::mission::inbox_view::ID,
            title: "Inbox".into(),
            data: ViewData {
                items: crate::sources::inbox::inbox_from(nodes, now),
                ..ViewData::default()
            },
            loaded: true,
        };
        let commit = Commit {
            hash: "3f2a91c".into(),
            subject: "Hold the lock".into(),
            at: 1_790_000_000,
            files: vec!["src/lock.rs".into()],
        };
        let links = HashMap::from([("ABC-1".to_string(), commit)]);
        let mut seen = view_of(Audience::Full, &view, None, Vec::new(), &|_, _| Vec::new());
        tell(&mut seen, &view, &links, now, &TimeZone::UTC);
        seen
    }

    fn node(id: &str, kind: &str, at: &str, ticket: &str, comment: Value) -> Value {
        json!({ "id": id, "type": kind, "createdAt": at, "actor": { "id": "u-ada", "name": "Ada" },
                "issue": { "identifier": ticket, "title": "Do it", "url": "https://linear.app/x" },
                "comment": comment })
    }

    #[test]
    fn the_notifications_stand_by_day_each_with_who_did_what() {
        let comment =
            json!({ "id": "c-1", "body": "can you\nlook", "url": "https://linear.app/x#c" });
        let seen = sent(&[
            node(
                "1",
                "issueAssignedToYou",
                "2026-10-29T09:00:00Z",
                "ABC-1",
                Value::Null,
            ),
            node(
                "2",
                "issueCommentMention",
                "2026-10-29T08:00:00Z",
                "ABC-2",
                comment.clone(),
            ),
            node(
                "3",
                "issueNewComment",
                "2026-10-28T08:00:00Z",
                "ABC-1",
                comment,
            ),
        ]);
        let days: Vec<(&str, usize)> = seen
            .groups
            .iter()
            .map(|g| (g.title.as_str(), g.items.len()))
            .collect();
        assert_eq!(days, [("Today", 2), ("Yesterday", 1)]);
        assert_eq!(seen.line, "Linear · 3 unread");
        let news = |day: usize, at: usize| seen.groups[day].items[at].news.clone().unwrap();
        assert_eq!((news(0, 0).did, news(0, 0).said), (is::Did::Assigned, None));
        assert_eq!(news(0, 0).landed.map(|c| c.at), Some(1_790_000_000_000));
        assert_eq!(news(0, 1).did, is::Did::Mentioned);
        assert_eq!(news(0, 1).said.as_deref(), Some("can you look"));
        assert_eq!(news(0, 1).landed, None);
        assert_eq!(news(1, 0).did, is::Did::Commented);
        assert_eq!(news(1, 0).comment.as_deref(), Some("c-1"));
        assert_eq!(news(1, 0).by, "Ada");
    }

    #[test]
    fn an_empty_inbox_says_what_it_did() {
        let seen = sent(&[]);
        assert!(seen.groups.is_empty());
        assert!(!seen.line.contains("unread"), "{}", seen.line);
    }
}
