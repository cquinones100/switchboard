use super::*;
use crate::git::{Change as Diff, Entry, Section};
use crate::place::place;
use crate::story::{self, Story};
use serde_json::json;

const MIGRATION: &str = "diff --git a/db/migrate/001_check_ins.sql b/db/migrate/001_check_ins.sql\n\
new file mode 100644\n\
--- /dev/null\n\
+++ b/db/migrate/001_check_ins.sql\n\
@@ -0,0 +1,9 @@\n\
+CREATE TABLE check_ins (\n\
+  event_id bigint NOT NULL REFERENCES events ON DELETE CASCADE,\n\
+  person_id bigint NOT NULL REFERENCES people,\n\
+  checked_in_by bigint REFERENCES people,\n\
+  kiosk_code text\n\
+);\n\
+CREATE UNIQUE INDEX ON check_ins (event_id, person_id);\n\
+ALTER TABLE signups DROP CONSTRAINT signups_rsvp_id_fkey;\n\
+DROP TABLE legacy_rsvps;\n";

const APP: &str = "diff --git a/src/desk.rs b/src/desk.rs\n@@ -1 +1 @@\n-old\n+new\n";

fn entry(path: &str, additions: usize, deletions: usize, status: char) -> Entry {
    Entry {
        path: path.into(),
        additions,
        deletions,
        section: Section::Committed,
        old_path: None,
        status,
        binary: false,
    }
}

fn change(migration: &str) -> Diff {
    Diff {
        diff: format!("{APP}{migration}"),
        entries: vec![
            entry("src/desk.rs", 1, 1, 'M'),
            entry("db/migrate/001_check_ins.sql", 9, 0, 'A'),
        ],
        ..Default::default()
    }
}

fn answer() -> serde_json::Value {
    let m = "db/migrate/001_check_ins.sql#1";
    json!({
        "title": "Check guests in at the desk",
        "chapters": [
            {"id": "c1", "title": "Desk lists arrivals", "hunks": [{"id": "src/desk.rs#1", "note": ""}]},
            {"id": "c2", "title": "Check-ins are stored", "hunks": [{"id": m, "note": ""}], "schema": [
                {"name": "check_ins", "change": "added", "hunks": [m], "columns": [
                    {"name": "event_id", "change": "added", "type": "bigint",
                     "constraints": [{"says": "not null", "code": "NOT NULL"}], "why": "which event the guest came to"},
                    {"name": "person_id", "change": "added", "type": "bigint", "constraints": [], "why": "who arrived"},
                    {"name": "kiosk_code", "change": "added", "type": "uuid",
                     "constraints": [{"says": "default random", "code": "DEFAULT gen_random_uuid()"}], "why": ""},
                    {"name": "badge_color", "change": "added", "type": "text", "why": "made up"}
                ], "indexes": [
                    {"columns": ["event_id", "person_id"], "unique": true, "why": "once per event"},
                    {"columns": ["badge_color"], "unique": false, "why": "made up"}
                ], "references": [
                    {"columns": ["event_id"], "table": "events", "on_delete": "cascade", "change": "added"},
                    {"columns": ["person_id"], "table": "people", "on_delete": "restrict", "change": "added"},
                    {"columns": ["checked_in_by"], "table": "people", "on_delete": "", "change": "added"},
                    {"columns": ["badge_id"], "table": "badges", "on_delete": "cascade", "change": "added"}
                ]},
                {"name": "signups", "change": "changed", "hunks": [m], "columns": [], "references": [
                    {"columns": ["rsvp_id"], "table": "legacy_rsvps", "on_delete": "", "change": "dropped",
                     "name": "signups_rsvp_id_fkey"}
                ]},
                {"name": "legacy_rsvps", "change": "dropped", "hunks": [m]},
                {"name": "desks", "change": "added", "hunks": ["src/desk.rs#1"], "columns": [{"name": "new"}]}
            ]}
        ],
        "tests": []
    })
}

fn told(change: &Diff) -> Story {
    let (entries, files, hunks) = story::told_of(change);
    let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
    story::parse(&answer().to_string(), &paths, &files, &hunks).unwrap()
}

#[test]
fn the_schema_block_keeps_only_what_its_hunks_hold() {
    let story = told(&change(MIGRATION));
    let schema = &story.chapter(2).unwrap().schema;
    let names: Vec<&str> = schema.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["check_ins", "signups", "legacy_rsvps"],
        "an entity whose hunks are another chapter's is dropped"
    );
    let check_ins = &schema[0];
    let columns: Vec<&str> = check_ins.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        columns,
        ["event_id", "person_id", "kiosk_code"],
        "a column no hunk names is dropped"
    );
    assert_eq!(check_ins.columns[0].kind.as_deref(), Some("bigint"));
    assert_eq!(
        check_ins.columns[0].constraints,
        Some(vec!["not null".to_string()])
    );
    let kiosk = &check_ins.columns[2];
    assert_eq!(kiosk.kind, None, "a type no hunk states is not shown");
    assert_eq!(
        kiosk.constraints, None,
        "a constraint whose code no hunk holds"
    );
    assert_eq!(kiosk.why, "", "no reason given");
    assert_eq!(
        check_ins.indexes.len(),
        1,
        "an index of invented columns is dropped"
    );
    assert!(check_ins.indexes[0].unique);
    let refs: Vec<(&str, Option<&str>)> = check_ins
        .references
        .iter()
        .map(|r| (r.columns[0].as_str(), r.on_delete.as_deref()))
        .collect();
    assert_eq!(
        refs,
        [
            ("event_id", Some("cascade")),
            ("person_id", None),
            ("checked_in_by", None)
        ],
        "a reference from a column no hunk names is dropped, and an on-delete rule no hunk states is not shown"
    );
    let removed = &schema[1].references[0];
    assert!(removed.removed && removed.columns.is_empty());
    assert_eq!(
        removed.table.as_deref(),
        Some("legacy_rsvps"),
        "a dropped constraint the hunks name is kept, its columns not shown"
    );
    assert_eq!(schema[2].state, State::Dropped);
}

#[test]
fn an_edited_hunk_drops_its_entities_until_it_is_told_again() {
    let story = told(&change(MIGRATION));
    let same = place(&story, &change(MIGRATION));
    assert_eq!(same.chapter(2).unwrap().schema.len(), 3);
    let edited = MIGRATION.replace("ON DELETE CASCADE", "ON DELETE RESTRICT");
    let placed = place(&story, &change(&edited));
    assert!(
        placed.chapter(2).unwrap().schema.is_empty(),
        "every entity cites the edited hunk"
    );
    assert!(
        !placed.hunks_of(2).is_empty() || !placed.hunks_of(3).is_empty(),
        "the chapter's hunks still show"
    );
}

#[test]
fn the_markdown_shows_each_entity_as_a_table_and_the_references_as_a_list() {
    let story = told(&change(MIGRATION));
    let md = story::markdown(&story);
    assert!(md.contains("`check_ins` added"), "{md}");
    assert!(md.contains("| Column | Type | Constraints | Why |"), "{md}");
    assert!(
        md.contains("| + `kiosk_code` | not shown | not shown | no reason given |"),
        "{md}"
    );
    assert!(
        md.contains("- Unique (event_id, person_id): once per event"),
        "{md}"
    );
    assert!(
        md.contains("- check_ins (event_id) → events (existing), on delete cascade"),
        "{md}"
    );
    assert!(
        md.contains("- removed: signups (not shown) → legacy_rsvps, on delete not shown"),
        "{md}"
    );
    assert!(md.contains("`legacy_rsvps` dropped"), "{md}");
}

#[test]
fn an_older_story_reads_with_no_schema() {
    let mut value = serde_json::to_value(told(&change(MIGRATION))).unwrap();
    for c in value["chapters"].as_array_mut().unwrap() {
        c.as_object_mut().unwrap().remove("schema");
    }
    let story: Story = serde_json::from_value(value).unwrap();
    assert!(story.chapters.iter().all(|c| c.schema.is_empty()));
}

fn reference(columns: &[&str], table: &str) -> Reference {
    Reference {
        columns: columns.iter().map(|c| c.to_string()).collect(),
        table: Some(table.into()),
        on_delete: None,
        removed: false,
    }
}

fn entity(name: &str, references: Vec<Reference>) -> Entity {
    Entity {
        name: name.into(),
        references,
        ..Default::default()
    }
}

#[test]
fn the_figure_draws_every_reference_two_into_one_table_included() {
    let entities = vec![
        entity("badges", vec![reference(&["check_in_id"], "check_ins")]),
        entity(
            "check_ins",
            vec![
                reference(&["event_id"], "events"),
                reference(&["person_id"], "people"),
                reference(&["checked_in_by"], "people"),
            ],
        ),
    ];
    let layout = layout(&entities).unwrap();
    assert_eq!(layout.arrows.len(), 4);
    let column = |t: &str| layout.boxes.iter().find(|b| b.table == t).unwrap().column;
    assert_eq!(
        (
            column("badges"),
            column("check_ins"),
            column("events"),
            column("people")
        ),
        (0, 1, 2, 2)
    );
    let people = layout
        .boxes
        .iter()
        .position(|b| b.table == "people")
        .unwrap();
    let into: Vec<usize> = layout
        .arrows
        .iter()
        .filter(|a| a.to == people)
        .map(|a| a.row)
        .collect();
    assert_eq!(into.len(), 2, "both arrows into people");
    assert_ne!(into[0], into[1], "each on a row of its own");
    let events = &layout.boxes[layout
        .boxes
        .iter()
        .position(|b| b.table == "events")
        .unwrap()];
    let people = &layout.boxes[people];
    assert!(
        events.bottom < people.top || people.bottom < events.top,
        "boxes of a column don't overlap"
    );
}

#[test]
fn a_reference_that_loops_or_skips_a_column_is_listed_instead() {
    let to_itself = vec![entity("people", vec![reference(&["parent_id"], "people")])];
    assert_eq!(layout(&to_itself), None);
    let skips = vec![
        entity(
            "a",
            vec![reference(&["b_id"], "b"), reference(&["c_id"], "c")],
        ),
        entity("b", vec![reference(&["c_id"], "c")]),
    ];
    assert_eq!(layout(&skips), None, "a to c passes b's column");
}
