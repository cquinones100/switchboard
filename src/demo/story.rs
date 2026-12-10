//! The story M-d tells of the billing history CSV export's branch, made up
//! as the rest of the demo is, so the diff opens on a Story view with its
//! case, three chapters and habits under two of them, and never asks
//! Claude, whose `claude -p` the demo refuses.
//!
//! `make_repo` commits `FILES` on `BRANCH` (a page's button, a route, a
//! helper and its test) in place of the other branches' one file. `seed`
//! keeps `STORY` in the cache's `diff-story/` under the key M-d gives that
//! change (the diff's `story::key_of`), with its `.model` file and the
//! habits beside it (the diff's `habits::file`), as the diff keeps a story
//! it told, in the workspace's cache and the standalone diff's own
//! (`~/.cache/switchboard-diff`), and lists the worktree as answered
//! "Always" in the standalone diff's own `trusted` file, so the diff run
//! alone there shows the story and its habits and asks nothing. The key
//! holds the diff git prints, which your own git config
//! could change, so `seed` runs in the services' process (`serve_services`),
//! whose git reads the demo's home and none of yours, as M-d's does.

use std::path::Path;

use anyhow::{Context, Result};

use crate::diff::habits::{Finding, Habit, Habits, Look, Place};
use crate::diff::{git, habits, story, tell};
use crate::util;

/// The branch whose change the story tells.
pub const BRANCH: &str = "abc-21-billing-csv";

/// The branch's change: each file and its text.
pub const FILES: &[(&str, &str)] = &[
    (
        "src/pages/billing.ts",
        r#"// web: the billing page's actions

export function billingActions(invoices: number) {
  return [
    { label: "Update card", href: "/billing/card" },
    {
      label: "Download CSV",
      href: "/billing/history.csv",
      disabled: invoices === 0,
    },
  ];
}
"#,
    ),
    (
        "src/routes/billing.ts",
        r#"// web: the billing routes

import { invoicesOf } from "../billing/invoices";
import { toCsv } from "../billing/csv";

export async function historyCsv(account: string) {
  const invoices = await invoicesOf(account);
  const day = new Date().toISOString().slice(0, 10);
  return new Response(toCsv(invoices), {
    headers: {
      "Content-Type": "text/csv; charset=utf-8",
      "Content-Disposition": `attachment; filename="billing-history-${day}.csv"`,
    },
  });
}
"#,
    ),
    (
        "src/billing/csv.ts",
        r#"// web: invoices as CSV

export type Invoice = {
  number: string;
  issued: Date;
  description: string;
  cents: number;
};

const HEADER = ["Invoice", "Date", "Description", "Amount"];

export function isoDate(at: Date): string {
  return at.toISOString().slice(0, 10);
}

function escape(field: string): string {
  if (field.includes('"')) {
    return `"${field.replaceAll('"', '""')}"`;
  }
  if (field.includes(",")) {
    return `"${field}"`;
  }
  if (field.includes("\n")) {
    return `"${field}"`;
  }
  return field;
}

export function toCsv(invoices: Invoice[]): string {
  const rows = invoices.map((i) => [
    i.number,
    isoDate(i.issued),
    i.description,
    (i.cents / 100).toFixed(2),
  ]);
  return [HEADER, ...rows].map((r) => r.map(escape).join(",")).join("\n") + "\n";
}
"#,
    ),
    (
        "src/billing/csv.test.ts",
        r#"// web: invoices as CSV, tested

import { toCsv } from "./csv";

test("a description with a comma is quoted", () => {
  const csv = toCsv([
    {
      number: "INV-1042",
      issued: new Date("2026-11-03"),
      description: "Pro plan, yearly",
      cents: 12000,
    },
  ]);
  expect(csv).toBe(
    'Invoice,Date,Description,Amount\nINV-1042,2026-11-03,"Pro plan, yearly",120.00\n',
  );
});
"#,
    ),
];

/// The story, as Claude would have answered it (the diff's `story::parse`
/// reads it).
pub const STORY: &str = r#"{
  "title": "Let a customer download their billing history as CSV",
  "problem": "Today, the billing page lists each invoice but gives no way to take them out, so customers ask support to send their history to their accountants.",
  "before": "The billing page has only Update card, and a customer copies each invoice by hand.",
  "after": "A Download CSV button saves the whole history as one file, a row per invoice, with INV-1042's \"Pro plan, yearly\" kept in one column.",
  "why": "A file the browser downloads opens in every spreadsheet and needs no new page.",
  "instead": "",
  "watch": "Check that a description holding a quote, a comma or a line break stays in one column.",
  "example": {
    "file": "src/billing/csv.test.ts",
    "test": "a description with a comma is quoted",
    "name": "invoice INV-1042",
    "input": "An invoice of 120 dollars whose description, \"Pro plan, yearly\", holds a comma; before the change there was no CSV to put it in.",
    "output": "The header, then one row, INV-1042,2026-11-03,\"Pro plan, yearly\",120.00, the description quoted whole."
  },
  "chapters": [
    {
      "id": "c1",
      "title": "Download CSV button",
      "claim": "The billing page offers Download CSV beside Update card, so the history is one click away.",
      "how": "billingActions adds the button, linking to /billing/history.csv, disabled for an account with no invoices.",
      "why": "customers had no way to take their history out",
      "decided": "The button is disabled rather than hidden with no invoices, so customers learn it is there.",
      "instead": "",
      "watch": "",
      "hunks": [{"id": "src/pages/billing.ts#1", "note": "The button, after Update card."}],
      "files": []
    },
    {
      "id": "c2",
      "title": "Route sends the file",
      "claim": "GET /billing/history.csv answers with the account's invoices as a file the browser saves.",
      "how": "historyCsv loads the invoices with invoicesOf, turns them into text with toCsv, and names the file by today's date.",
      "why": "a link needs a response the browser keeps as a download",
      "decided": "The whole file is built in memory rather than streamed.",
      "instead": "",
      "watch": "An account with thousands of invoices builds the whole file before its first byte goes out.",
      "hunks": [{"id": "src/routes/billing.ts#1", "note": "Content-Disposition makes it a download named by the day."}],
      "files": []
    },
    {
      "id": "c3",
      "title": "Rows quoted safely",
      "claim": "Each invoice becomes one row, a field quoted wherever it holds a comma, a quote or a line break.",
      "how": "toCsv writes the header, then each invoice's number, date, description and amount through escape, joined by commas.",
      "why": "a comma in a description would split it over two columns",
      "decided": "Amounts are written in dollars with two decimals rather than in cents.",
      "instead": "",
      "watch": "A quote inside a field is doubled, as spreadsheets read it.",
      "hunks": [{"id": "src/billing/csv.ts#1", "note": ""}],
      "files": []
    }
  ],
  "flow": true,
  "edges": [
    {"from": "c3", "to": "c2", "says": "INV-1042,…"},
    {"from": "c2", "to": "c1", "says": "history.csv"},
    {"from": "c1", "to": "you", "says": "one click"}
  ],
  "tests": [{"id": "src/billing/csv.test.ts#1", "covers": ["src/billing/csv.ts#1"]}]
}
"#;

/// What the look for habits found of `STORY`: the route repeating the
/// helper's date, and a shorter way to the helper's quoting.
pub fn found() -> Habits {
    let place = |path: &str, line: usize, code: &str| Place {
        path: path.into(),
        line,
        code: code.into(),
    };
    Habits {
        look: Look::Found,
        findings: vec![
            Finding {
                chapter: 2,
                habit: Habit::Duplicate,
                says: "historyCsv works out today's date with toISOString().slice(0, 10), which isoDate in src/billing/csv.ts already does.".into(),
                places: vec![
                    place(
                        "src/routes/billing.ts",
                        8,
                        "const day = new Date().toISOString().slice(0, 10);",
                    ),
                    place(
                        "src/billing/csv.ts",
                        13,
                        "return at.toISOString().slice(0, 10);",
                    ),
                ],
            },
            Finding {
                chapter: 3,
                habit: Habit::Route,
                says: "escape tests a quote, a comma and a line break in three ifs; one test of /[\",\\n]/ and one replaceAll do the same.".into(),
                places: vec![place("src/billing/csv.ts", 20, "if (field.includes(\",\")) {")],
            },
        ],
        cut: Vec::new(),
    }
}

/// Keeps `STORY` and its habits in the demo's cache for the change of
/// `BRANCH`'s worktree in `home`, each file of it unless it is kept already. Run in the
/// demo's environment (`serve_services`), so its git reads the demo's
/// config, as M-d's does.
pub fn seed(home: &Path) -> Result<()> {
    let wt = super::worktree(home, BRANCH);
    let change = git::read_change(&wt, "main").context("reading the branch's change")?;
    let (key, _) = story::key_of(&change);
    // The caches M-d reads in the demo, `paths::cache_dir()` under its
    // home, and `switchboard-diff`'s own.
    for cache in [".cache/switchboard", ".cache/switchboard-diff"] {
        seed_in(&home.join(cache).join("diff-story"), &key, &change)?;
    }
    // The repository answered "Always" in the standalone diff's own list,
    // by its main clone's real path (`switchboard_diff::trusted`), so it shows the
    // habits kept with no question, as the workspace's diff does.
    let trusted = home.join(".local/state/switchboard-diff/trusted");
    let real = switchboard_diff::trusted::repository(&wt).context("the worktree's repository")?;
    let line = format!("{}\n", real.display());
    let mut text = util::read_text(&trusted).unwrap_or_default();
    if !text.lines().any(|l| Path::new(l) == real) {
        text.push_str(&line);
        util::write_atomic(&trusted, text)?;
    }
    Ok(())
}

/// Keeps `STORY`, its `.model` file and its habits in the story cache
/// `dir` under `key`, each unless it is kept already.
fn seed_in(dir: &Path, key: &str, change: &git::Change) -> Result<()> {
    let file = dir.join(format!("{key}.txt"));
    let named =
        |path: std::path::PathBuf| dir.join(path.file_name().expect("a file of the story's cache"));
    // Each written where it is missing, so a build whose habits' `VERSION`
    // names another file finds them kept too; the story last, which M-d
    // reads its `.model` beside.
    let model = named(tell::model_file(&file));
    if !model.is_file() {
        let at = util::now_ms();
        util::write_atomic(model, format!("haiku\ncommits\n{at}\n{}\n", change.right))?;
    }
    let found_file = named(habits::file(key, &change.right));
    if !found_file.is_file() {
        util::write_atomic(found_file, serde_json::to_string(&found())?)?;
    }
    if !file.is_file() {
        util::write_atomic(&file, STORY)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree::{git_command, git_text};

    /// A repository whose branch commits `FILES` onto a first commit.
    fn repository(top: &Path) -> git::Change {
        let _ = std::fs::remove_dir_all(top);
        std::fs::create_dir_all(top).unwrap();
        let git = |args: &[&str]| {
            git_text(
                git_command(top)
                    .args(["-c", "user.name=Alex", "-c", "user.email=alex@example.com"])
                    .args([
                        "-c",
                        "commit.gpgsign=false",
                        "-c",
                        "core.hooksPath=/dev/null",
                    ])
                    .args(args),
            )
            .unwrap()
        };
        git(&["init", "-q", "-b", "main"]);
        util::write_atomic(top.join("README.md"), "# web\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "Start the project"]);
        git(&["checkout", "-q", "-b", BRANCH]);
        for (path, text) in FILES {
            util::write_atomic(top.join(path), text).unwrap();
        }
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "Export the billing history as CSV"]);
        git::read_change(top, "main").unwrap()
    }

    #[test]
    fn the_seeded_story_is_told_of_the_branchs_change_with_its_habits() {
        let top = std::env::temp_dir().join(format!("demo-story-{}", std::process::id()));
        let change = repository(&top);
        let (_, paths) = story::key_of(&change);
        let (_, files, hunks) = story::told_of(&change);
        let mut told = story::parse(STORY, &paths, &files, &hunks).expect("the story parses");
        story::check_example(&mut told, &files, &hunks);

        assert_eq!(
            told.case.title,
            "Let a customer download their billing history as CSV"
        );
        let titles: Vec<&str> = told
            .chapters
            .iter()
            .filter(|c| c.kind == story::Kind::Told)
            .map(|c| c.title.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "Download CSV button",
                "Route sends the file",
                "Rows quoted safely"
            ]
        );
        assert!(told.missed.is_none());
        // Every hunk of the change is the story's: the source in its
        // chapters, the test a test, and the example the test's.
        for note in told.hunks.values().flatten() {
            assert!(
                note.chapter > 0 || note.test,
                "{} is in no chapter",
                note.id
            );
        }
        assert_eq!(
            told.example.as_ref().map(|e| e.file.as_str()),
            Some("src/billing/csv.test.ts")
        );

        // Each place the habits name holds the code they quote, so none is
        // dropped where they are shown.
        let mut found = found();
        habits::check_committed(&top, &change.right, &mut found);
        assert_eq!(found, super::found());
        let _ = std::fs::remove_dir_all(&top);
    }
}
