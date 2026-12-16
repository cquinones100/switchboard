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
                     "constraints": ["NOT NULL"], "why": "which event the guest came to"},
                    {"name": "person_id", "change": "added", "type": "bigint", "constraints": [], "why": "who arrived"},
                    {"name": "kiosk_code", "change": "added", "type": "uuid",
                     "constraints": ["DEFAULT gen_random_uuid()"], "why": ""},
                    {"name": "checked_in_by", "change": "added", "type": "int", "why": "who checked them in"},
                    {"name": "badge_color", "change": "added", "type": "text", "why": "made up"}
                ], "indexes": [
                    {"columns": ["event_id", "person_id"], "unique": true, "why": "once per event",
                     "code": "CREATE UNIQUE INDEX ON check_ins (event_id, person_id)"},
                    {"columns": ["badge_color"], "unique": false, "why": "made up", "code": "CREATE INDEX ON check_ins (badge_color)"},
                    {"columns": ["kiosk_code"], "unique": true, "why": "made up", "code": "kiosk_code text"},
                    {"columns": ["event_id", "kiosk_code"], "unique": true, "why": "made up",
                     "code": "CREATE UNIQUE INDEX ON check_ins (event_id, person_id)"}
                ], "references": [
                    {"columns": ["event_id"], "table": "events", "on_delete": "cascade", "change": "added",
                     "code": "event_id bigint NOT NULL REFERENCES events ON DELETE CASCADE"},
                    {"columns": ["person_id"], "table": "people", "on_delete": "restrict", "change": "added",
                     "code": "person_id bigint NOT NULL REFERENCES people"},
                    {"columns": ["checked_in_by"], "table": "people", "on_delete": "", "change": "added",
                     "code": "checked_in_by bigint REFERENCES people"},
                    {"columns": ["badge_id"], "table": "badges", "on_delete": "cascade", "change": "added",
                     "code": "badge_id bigint REFERENCES badges"},
                    {"columns": ["kiosk_code"], "table": "events", "on_delete": "", "change": "added", "code": "kiosk_code text"}
                ]},
                {"name": "signups", "change": "changed", "hunks": [m], "columns": [], "references": [
                    {"columns": ["rsvp_id"], "table": "legacy_rsvps", "on_delete": "", "change": "dropped",
                     "name": "signups_rsvp_id_fkey", "code": "ALTER TABLE signups DROP CONSTRAINT signups_rsvp_id_fkey"}
                ]},
                {"name": "legacy_rsvps", "change": "dropped", "hunks": [m]},
                {"name": "payments", "change": "added", "hunks": [m]},
                {"name": "events", "change": "changed", "hunks": [m, "src/desk.rs#1"]},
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
        "an entity citing another chapter's hunk, or one its hunks don't name, is dropped"
    );
    let check_ins = &schema[0];
    let columns: Vec<&str> = check_ins.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        columns,
        ["event_id", "person_id", "kiosk_code", "checked_in_by"],
        "a column no hunk names is dropped"
    );
    assert_eq!(check_ins.columns[0].kind.as_deref(), Some("bigint"));
    assert_eq!(
        check_ins.columns[0].constraints,
        Some(vec!["NOT NULL".to_string()])
    );
    let kiosk = &check_ins.columns[2];
    assert_eq!(kiosk.kind, None, "a type no hunk states is not shown");
    assert_eq!(
        kiosk.constraints, None,
        "a constraint whose code no hunk holds"
    );
    assert_eq!(kiosk.why, "", "no reason given");
    assert_eq!(
        check_ins.columns[3].kind, None,
        "int is no type of a column declared bigint"
    );
    assert_eq!(
        check_ins.indexes.len(),
        1,
        "an index of invented columns, or one no declaration holds whole, is dropped"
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
        (removed.table.as_deref(), removed.name.as_deref()),
        (None, Some("signups_rsvp_id_fkey")),
        "a dropped constraint the hunks name is kept by its name, its columns and table not shown"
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
    let md = story::markdown(&story, &crate::git::Read::default(), None);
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
        md.contains(
            "- removed: signups (not shown) → not shown, on delete not shown, constraint signups_rsvp_id_fkey"
        ),
        "{md}"
    );
    let dropped = md
        .split("`legacy_rsvps` dropped")
        .nth(1)
        .unwrap_or_default();
    assert!(
        dropped.contains("| Column | Type | Constraints | Why |"),
        "a dropped table with no columns keeps its head: {md}"
    );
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
        name: None,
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

#[test]
fn a_fact_the_change_removes_is_never_read_as_one_it_adds() {
    let hunk = " CREATE TABLE orders (\n\
-  customer_id bigint REFERENCES customers ON DELETE CASCADE\n\
+  customer_id bigint REFERENCES customers ON DELETE RESTRICT\n\
\x20);";
    let answer = |rule: &str| {
        json!([{"name": "orders", "change": "changed", "hunks": ["h"], "references": [
            {"columns": ["customer_id"], "table": "customers", "on_delete": rule, "change": "added",
             "code": format!("customer_id bigint REFERENCES customers ON DELETE {rule}")}
        ]}])
    };
    let lookup = |id: &str| Some(id.to_string());
    let held = |_: &str| Some(hunk.to_string());
    let rules = |rule: &str| -> Vec<Option<String>> {
        read(Some(&answer(rule)), &lookup, &held)[0]
            .references
            .iter()
            .map(|r| r.on_delete.clone())
            .collect()
    };
    assert_eq!(rules("RESTRICT"), [Some("RESTRICT".to_string())]);
    assert!(
        rules("CASCADE").is_empty(),
        "the removed line's rule is no reference the change adds"
    );
}

const TWO_TABLES: &str = "diff --git a/db/schema.sql b/db/schema.sql\n\
--- a/db/schema.sql\n\
+++ b/db/schema.sql\n\
@@ -1,2 +1,3 @@\n\
\x20CREATE TABLE orders (\n\
+  attempts integer,\n\
\x20  id bigint\n\
@@ -20,2 +21,3 @@\n\
\x20CREATE TABLE payments (\n\
+  attempts integer,\n\
\x20  id bigint\n";

#[test]
fn two_identical_edits_to_two_tables_keep_both_tables() {
    let change = Diff {
        diff: TWO_TABLES.into(),
        entries: vec![entry("db/schema.sql", 2, 0, 'M')],
        ..Default::default()
    };
    let column =
        json!([{"name": "attempts", "change": "added", "type": "integer", "why": "retries"}]);
    let answer = json!({
        "title": "Count attempts",
        "chapters": [{"id": "c1", "title": "Attempts are kept", "hunks": [
            {"id": "db/schema.sql#1", "note": ""}, {"id": "db/schema.sql#2", "note": ""}
        ], "schema": [
            {"name": "orders", "change": "changed", "hunks": ["db/schema.sql#1"], "columns": column},
            {"name": "payments", "change": "changed", "hunks": ["db/schema.sql#2"], "columns": column}
        ]}],
        "tests": []
    });
    let (entries, files, hunks) = story::told_of(&change);
    let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
    let told = story::parse(&answer.to_string(), &paths, &files, &hunks).unwrap();
    assert_eq!(told.chapter(1).unwrap().schema.len(), 2, "{told:?}");
    let placed = place(&told, &change);
    let names: Vec<&str> = placed
        .chapter(1)
        .unwrap()
        .schema
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(names, ["orders", "payments"]);
}

#[test]
fn the_figure_tries_another_order_before_listing() {
    let entities = vec![
        entity(
            "orders",
            vec![
                reference(&["customer_id"], "customers"),
                reference(&["address_id"], "addresses"),
            ],
        ),
        entity("invoices", vec![reference(&["customer_id"], "customers")]),
    ];
    assert!(
        layout(&entities).is_some(),
        "both arrows into customers beside each other"
    );
}

#[test]
fn the_markdown_keeps_angle_brackets_as_text() {
    let e = Entity {
        name: "events".into(),
        columns: vec![Column {
            name: "tags".into(),
            kind: Some("ARRAY<STRING>".into()),
            why: "a <b> tag".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let md = markdown(&[e], &HashSet::new()).join("\n");
    assert!(
        md.contains("| `ARRAY<STRING>` |") && md.contains("a \\<b\\> tag"),
        "{md}"
    );
}

#[test]
fn two_chains_side_by_side_stack_in_the_figure() {
    let entities = vec![
        entity("a", vec![reference(&["b_id"], "b")]),
        entity("b", vec![reference(&["c_id"], "c")]),
        entity("d", vec![reference(&["e_id"], "e")]),
        entity("e", vec![reference(&["f_id"], "f")]),
    ];
    assert!(layout(&entities).is_some());
}

/// The schema `answer` gives for one hunk whose lines are `hunk`.
fn read_one(hunk: &str, answer: serde_json::Value) -> Vec<Entity> {
    read(Some(&answer), &|id| Some(id.to_string()), &|_| {
        Some(hunk.to_string())
    })
}

#[test]
fn a_column_takes_only_the_facts_of_its_own_declaration() {
    let hunk = "+CREATE TABLE orders (id bigint NOT NULL DEFAULT 'US', note text);";
    let e = read_one(
        hunk,
        json!([{"name": "orders", "hunks": ["h"], "columns": [
            {"name": "note", "type": "bigint", "constraints": ["NOT NULL"]},
            {"name": "id", "type": "bigint", "constraints": ["NOT NULL", "DEFAULT 'us'", "DEFAULT 'US'"]}
        ]}]),
    );
    let note = &e[0].columns[0];
    assert_eq!((note.kind.as_deref(), &note.constraints), (None, &None));
    assert_eq!(
        e[0].columns[1].constraints,
        Some(vec!["NOT NULL".to_string(), "DEFAULT 'US'".to_string()]),
        "a literal keeps its case"
    );
}

#[test]
fn an_index_or_reference_shows_only_with_its_whole_key_and_own_rules() {
    let hunk = "+CREATE TABLE orders (tenant_id bigint, order_id bigint, customer_id bigint,\n\
+  FOREIGN KEY (tenant_id, customer_id) REFERENCES customers (tenant_id, id) ON UPDATE CASCADE);\n\
+CREATE UNIQUE INDEX ON orders (tenant_id, order_id);\n\
+add_index :orders, [:customer_id, :order_id], unique: false";
    let fk = "FOREIGN KEY (tenant_id, customer_id) REFERENCES customers (tenant_id, id) ON UPDATE CASCADE";
    let e = read_one(
        hunk,
        json!([{"name": "orders", "hunks": ["h"], "indexes": [
            {"columns": ["order_id"], "unique": true, "code": "CREATE UNIQUE INDEX ON orders (tenant_id, order_id)"},
            {"columns": ["tenant_id", "order_id"], "unique": true, "code": "CREATE UNIQUE INDEX ON orders (tenant_id, order_id)"},
            {"columns": ["customer_id", "order_id"], "unique": true, "code": "add_index :orders, [:customer_id, :order_id], unique: false"}
        ], "references": [
            {"columns": ["id"], "table": "customers", "on_delete": "cascade", "code": fk},
            {"columns": ["tenant_id", "customer_id"], "table": "customers", "on_delete": "cascade", "code": fk}
        ]}]),
    );
    let indexes: Vec<(Vec<String>, bool)> = e[0]
        .indexes
        .iter()
        .map(|i| (i.columns.clone(), i.unique))
        .collect();
    assert_eq!(
        indexes,
        [
            (vec!["tenant_id".into(), "order_id".into()], true),
            (vec!["customer_id".into(), "order_id".into()], false)
        ]
    );
    let refs = &e[0].references;
    assert_eq!(
        refs.len(),
        1,
        "a reference keyed on the other table's columns is dropped"
    );
    assert_eq!(
        refs[0].on_delete, None,
        "an ON UPDATE rule is no on-delete rule"
    );
}

#[test]
fn an_entity_whose_cited_hunk_names_another_table_is_dropped() {
    let hunks = |id: &str| -> Option<String> {
        Some(match id {
            "a" => "+CREATE TABLE orders (id bigint);".into(),
            _ => "+ALTER TABLE payments ADD COLUMN retry_limit integer;".into(),
        })
    };
    let answer =
        json!([{"name": "orders", "hunks": ["a", "b"], "columns": [{"name": "retry_limit"}]}]);
    assert!(read(Some(&answer), &|id| Some(id.to_string()), &hunks).is_empty());
}

#[test]
fn a_line_moved_to_another_table_drops_the_first() {
    let e = Entity {
        name: "orders".into(),
        hunks: vec!["h".into()],
        ..Default::default()
    };
    let shown = |id: &str| Some(id.to_string());
    let moved = |_: &str| Some(" CREATE TABLE payments (\n+  attempts integer,".to_string());
    let kept = |_: &str| Some(" CREATE TABLE orders (\n+  attempts integer,".to_string());
    assert_eq!(super::place(&e, &shown, &moved), None);
    assert!(super::place(&e, &shown, &kept).is_some());
}

#[test]
fn a_type_or_constraint_counts_only_where_the_declaration_puts_it() {
    let hunk = "+  note text NOT NULL DEFAULT 'uuid',\n\
+  customer_id bigint REFERENCES customers,\n\
+  t.bigint :event_id, null: false";
    let e = read_one(
        &format!(" CREATE TABLE orders (\n{hunk}"),
        json!([{"name": "orders", "hunks": ["h"], "columns": [
            {"name": "note", "type": "uuid", "constraints": ["NULL", "NOT NULL"]},
            {"name": "customer_id", "type": "customers"},
            {"name": "event_id", "type": "bigint", "constraints": ["null: false"]}
        ]}]),
    );
    let facts: Vec<(Option<&str>, Option<Vec<String>>)> = e[0]
        .columns
        .iter()
        .map(|c| (c.kind.as_deref(), c.constraints.clone()))
        .collect();
    assert_eq!(
        facts,
        [
            (None, Some(vec!["NOT NULL".to_string()])),
            (None, None),
            (Some("bigint"), Some(vec!["null: false".to_string()]))
        ]
    );
}

#[test]
fn a_foreign_key_binds_its_source_and_target_and_its_whole_action() {
    let fk = "ALTER TABLE orders ADD FOREIGN KEY (buyer_id) REFERENCES customers (id) ON DELETE SET NULL";
    let index = "add_index :orders, [:status], name: :non_unique_status_lookup";
    let e = read_one(
        &format!("+{fk};\n+{index}"),
        json!([{"name": "orders", "hunks": ["h"], "references": [
            {"columns": ["id"], "table": "customers", "code": fk},
            {"columns": ["buyer_id"], "table": "orders", "on_delete": "NULL", "code": fk},
            {"columns": ["buyer_id"], "table": "customers", "on_delete": "set null", "code": fk}
        ], "indexes": [{"columns": ["status"], "unique": true, "code": index}]}]),
    );
    let refs: Vec<(Option<&str>, Option<&str>)> = e[0]
        .references
        .iter()
        .map(|r| (r.table.as_deref(), r.on_delete.as_deref()))
        .collect();
    assert_eq!(refs, [(None, None), (Some("customers"), Some("set null"))]);
    assert!(
        !e[0].indexes[0].unique,
        "an index's name says nothing of it"
    );
}

#[test]
fn a_hunk_header_names_the_entity_its_lines_change() {
    let hunk = " class Widget(models.Model):\n+    size = models.IntegerField()";
    let e = read_one(
        hunk,
        json!([{"name": "Widget", "hunks": ["h"], "columns": [{"name": "size"}]}]),
    );
    assert_eq!(e.len(), 1);
}

#[test]
fn the_markdown_keeps_a_literal_as_written() {
    let e = Entity {
        name: "orders".into(),
        columns: vec![Column {
            name: "state".into(),
            constraints: Some(vec!["DEFAULT '**pending**'".into()]),
            ..Default::default()
        }],
        ..Default::default()
    };
    let md = markdown(&[e], &HashSet::new()).join("\n");
    assert!(md.contains("| `DEFAULT '**pending**'` |"), "{md}");
}

#[test]
fn a_diamond_of_references_lays_out() {
    let entities = vec![
        entity(
            "a",
            vec![reference(&["b_id"], "b"), reference(&["c_id"], "c")],
        ),
        entity("b", vec![reference(&["d_id"], "d")]),
        entity("c", vec![reference(&["d_id"], "d")]),
    ];
    assert!(layout(&entities).is_some());
}

#[test]
fn an_inline_reference_keeps_its_source_column_and_target_table_apart() {
    let code = "ALTER TABLE orders ADD COLUMN \"buyer_id\" bigint REFERENCES customers(id) ON DELETE SET NULL (buyer_id)";
    let e = read_one(
        &format!("+{code};"),
        json!([{"name": "orders", "hunks": ["h"], "columns": [{"name": "buyer_id", "type": "bigint"}], "references": [
            {"columns": ["id"], "table": "customers", "code": code},
            {"columns": ["buyer_id"], "table": "id", "on_delete": "SET NULL", "code": code}
        ]}]),
    );
    assert_eq!(
        e[0].columns[0].kind.as_deref(),
        Some("bigint"),
        "a quoted name keeps its type"
    );
    let refs: Vec<(Vec<String>, Option<&str>, Option<&str>)> = e[0]
        .references
        .iter()
        .map(|r| {
            (
                r.columns.clone(),
                r.table.as_deref(),
                r.on_delete.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        refs,
        [(vec!["buyer_id".to_string()], None, Some("SET NULL"))]
    );
}

#[test]
fn common_declarations_keep_their_facts() {
    let sql = "ALTER TABLE orders ADD COLUMN external_reference_id bigint REFERENCES external_references(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED";
    let prisma = "buyer User @relation(fields: [buyerId], references: [id], onDelete: Cascade)";
    let django = "owner = models.ForeignKey(User, on_delete=models.CASCADE)";
    let hunk = format!(
        " model orders\n+{sql};\n+  {prisma}\n+  {django}\n+ALTER TABLE orders ALTER COLUMN amount TYPE bigint;\n+  api_key text,\n+  buyer bigint REFERENCES customers(id)"
    );
    let e = read_one(
        &hunk,
        json!([{"name": "orders", "hunks": ["h"],
        "columns": [{"name": "amount", "type": "bigint"}],
        "indexes": [{"columns": ["api_key"], "code": "api_key text"}],
        "references": [
            {"columns": ["external_reference_id"], "table": "external_references", "on_delete": "CASCADE", "code": sql},
            {"columns": ["id"], "table": "User", "code": prisma},
            {"columns": ["buyerId"], "table": "User", "on_delete": "Cascade", "code": prisma},
            {"columns": ["owner"], "table": "User", "on_delete": "models.CASCADE", "code": django},
            {"columns": ["buyer_id"], "table": "customers", "code": "buyer bigint REFERENCES customers(id)"}
        ]}]),
    );
    assert_eq!(e[0].columns[0].kind.as_deref(), Some("bigint"));
    assert!(
        e[0].indexes.is_empty(),
        "a column named api_key is no index"
    );
    let refs: Vec<(String, Option<&str>, Option<&str>)> = e[0]
        .references
        .iter()
        .map(|r| {
            (
                r.columns.join(","),
                r.table.as_deref(),
                r.on_delete.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        refs,
        [
            (
                "external_reference_id".into(),
                Some("external_references"),
                Some("CASCADE")
            ),
            ("buyerId".into(), Some("User"), Some("Cascade")),
            ("owner".into(), Some("User"), Some("models.CASCADE")),
        ]
    );
}

#[test]
fn a_table_pointing_at_none_sits_beside_what_points_at_it() {
    let entities = vec![
        entity(
            "orders",
            vec![
                reference(&["customer_id"], "customers"),
                reference(&["warehouse_id"], "warehouses"),
            ],
        ),
        entity("customers", vec![reference(&["region_id"], "regions")]),
    ];
    assert!(layout(&entities).is_some());
}

#[test]
fn a_removed_declaration_reads_whole_on_its_own_side() {
    let hunk = "-  FOREIGN KEY (buyer_id)\n+  FOREIGN KEY (account_id)\n   REFERENCES users(id)";
    let e = read_one(
        &format!(" CREATE TABLE orders (\n{hunk}"),
        json!([{"name": "orders", "hunks": ["h"], "references": [
            {"columns": ["buyer_id"], "table": "users", "change": "dropped", "code": "FOREIGN KEY (buyer_id) REFERENCES users(id)"}
        ]}]),
    );
    assert_eq!(e[0].references.len(), 1);
}
