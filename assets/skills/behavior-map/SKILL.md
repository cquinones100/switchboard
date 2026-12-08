---
name: behavior-map
description: Keep a behavior map of the work as it goes - the outcome, the behaviors found, how they relate, which one is current and how each stands - recorded with switchboard behavior-map event and drawn beside the tab's pane, with its history to step back through. With Settings' "Behavior map" on, Switchboard's instructions have Claude follow it for every change to what code does (a feature, a fix, a migration); use it too when the user asks for a behavior map or for visual supervision of the work and its discoveries. TDD is opt in: only when Settings' "Test first with the behavior map" is on or the user asks for it.
allowed-tools:
  - Bash(switchboard skill-path *)
  - Bash(switchboard behavior-map *)
  - Bash(gh pr view*)
---

# Behavior map

This is Switchboard's own copy, for repositories that have none. Before anything else, run `switchboard skill-path behavior-map`: if it prints a path other than this file's, read that file and follow it instead, with the same arguments, and stop reading here.

Make the work understandable at a glance, so the user can spot a wrong turn or confidently leave you working. The map is a shared, evolving specification: start small and welcome discoveries rather than predicting everything in advance. It supports optional supervision, not step-by-step approval. Keep using this method through the rest of the conversation until the task ends or the user changes it.

The map lives in Switchboard: you record each meaningful moment as an event with `switchboard behavior-map event`, and the behavior map view beside the tab's pane draws the latest one as a Mermaid flowchart, a picture where the terminal takes them, and keeps the history for the user to step back through. You never build a viewer, a page or a server of your own.

## Where the map lives

- The map's files are in `.behaviour-map/` in the folder where the task is being done (the kata folder, the relevant project of a monorepo), not automatically the repository's top or anywhere in your home. Follow another place when the user names one.
- Once the task has a PR, its map is in `.behaviour-map/prd-<n>/`, `<n>` the PR's verified number. When the PR opens, move the history there whole, after checking that `prd-<n>/` holds no other map and is a folder rather than a link: `mkdir -p .behaviour-map/prd-<n>`, then `mv .behaviour-map/history.jsonl .behaviour-map/prd-<n>/`, then, when there is one, `mv .behaviour-map/checkpoint.md .behaviour-map/prd-<n>/`. From then on pass `--pr <n>` to `event` and `path`. Never merge two tasks' histories or write over another map, and don't move older maps unless asked.
- Never stage or commit these files, or change the repository's ignore rules for them: `event` gives `.behaviour-map/` a `.gitignore` of its own, so git passes over it.
- `switchboard behavior-map path [--pr <n>] [dir]` prints where the history is; `dir` is the task's folder, the current one when left out, and both `event` and `path` take the same; `event` writes only at or below the folder it runs in.

## Recording an event

Give one event, as JSON, to `switchboard behavior-map event [--pr <n>] [dir] --json '<event>'`. It is checked before anything is written and stamped with the time and its number; one that isn't valid is refused with what was wrong and nothing is recorded, so fix it and send it again.

```json
{
  "kind": "red",
  "summary": "B2 fails as intended: an empty file imports no rows but reports success",
  "affected": ["B2"],
  "map": {
    "outcome": "Importing a CSV keeps every valid record and reports the rest",
    "groups": [{"id": "G1", "label": "Malformed input"}],
    "nodes": [
      {"id": "B1", "label": "Valid rows are imported", "status": "green",
       "examples": ["3 rows in, 3 records out"], "result": "import_test::valid passed"},
      {"id": "B2", "label": "An empty file is reported", "status": "red", "group": "G1",
       "examples": ["0 bytes -> 'nothing to import'"],
       "result": "import_test::empty failed: expected an error, got Ok(0)"},
      {"id": "B3", "label": "Duplicate ids?", "status": "question", "group": "G1",
       "reasons": ["Keep the first or the last? The ticket doesn't say."]}
    ],
    "edges": [{"from": "B1", "to": "B2", "label": "then"}],
    "current": "B2",
    "state": "active"
  }
}
```

- `kind`: one of `added`, `revised`, `outcome`, `current`, `red`, `green`, `refactored`, `verified`, `question`, `answered`, `discovery`, `deferred`, `discarded`, `stopped`, `resumed`, `finished`.
- `summary`: what happened and why, in a sentence the user reads in the view's history.
- `affected`: the ids of the behaviors it concerns (may be empty).
- `map`: the whole map as it now stands, every time, never a change against the last one. `nodes` are behaviors, each with a short stable `id` (letters, digits, `-` or `_`, up to 32, starting with a letter or digit), a short `label`, a `status` (`untested`, `red`, `green`, `question`, `discovery`, `deferred`, `discarded`), and optionally a `group` from `groups`, `examples`, the `result` of the test last seen and the `reasons` for a revision, deferral or discard. `edges` relate behaviors (`from`, `to`, an optional `label`); `current` is the behavior being worked on, or `null`; `state` is `active`, `waiting` (on the user), `finished` or `stopped`.

Pass the JSON on one line in single quotes, so nothing in it is read by the shell, writing an apostrophe in its text as `\u0027`; this form is the one Switchboard's permissions let run without asking:

```bash
switchboard behavior-map event --json '{"kind": "green", "summary": "...", "affected": ["B2"], "map": {...}}'
```

Each event carries the whole map so any moment is drawn again exactly as it was: never put a behavior into an earlier event than the one where it was found, never backdate, and say so in a `summary` where something wasn't recorded.

## Showing it

Once the first event is recorded, run `switchboard behavior-map show [dir]`, which opens the view in the side panel beside this pane and leaves the keys where they are. Run it again when the session resumes; it leaves an open view be. When it says there is no room beside the pane, say so in a line and go on: the history is still kept, and the user opens it with `M-p`'s "Show this tab's behavior map". When it says the setting is off, say in a line that the history is kept and that turning on "Behavior map" in Settings shows it, and go on. Don't run it again for every event: the view follows the history as it grows.

The view draws the outcome over the map, the current behavior lit, each status its own shape and color with a legend, and the behaviors listed by their ids under it with what changed at the latest event marked; `j` and `k` choose one and Enter shows its details; `h`, `l` and `G` step back, forward and back to the latest. The view only reads: the chat stays the way the user steers.

## Structure first, text on demand

The overview must show how behaviors relate, where work is happening and where uncertainty or changed scope deserves attention, without the user reading every behavior.

- Choose the structure the task has: branches, flows, groups or a connected graph. Express real relationships with edges, groups and short labels; don't invent relationships to fill the diagram.
- Keep one current behavior and the outcome visible. Group when the map grows, so a hundred cases don't mean a hundred boxes to read. Keep ids stable, since the user steers by them in chat.
- Put examples, full descriptions, test output and the reasons for decisions in a node's `examples`, `result` and `reasons`, which the view shows on Enter, not in its label.
- Keep intended behavior, observed test status and unresolved decisions distinct: a normal test red is `red`, a request for the user's input is `question`, a discovery is `discovery` until its scope is agreed, which is different from an authorized addition.
- Keep ids and groups stable between events, so the map doesn't rearrange itself; make additions and revisions show through their events rather than by redrawing everything.

## Start and resume

- Find this task's history before continuing: when the branch has a PR (`gh pr view` names it, `<n>`; when it fails for any reason but the branch having none, record nothing until it answers, since the history may be the PR's) and `switchboard behavior-map path --pr <n>` names a file that is there, that is it, and `--pr <n>` goes to `event` and `path` from then on; otherwise it is the top folder's, `.behaviour-map/history.jsonl`, never another PR's map. Read it and `checkpoint.md` beside it, and reconcile them with the code, the evidence and the user's latest instructions: saved state is not necessarily current. Record a `resumed` event with the reconciled map.
- Start with the intended outcome and just enough understanding to choose one useful behavior. Leave unexplored areas as a group or a `question` rather than enumerating hypothetical branches.

## Map the understanding

Organize by situations the user can observe, decisions and outcomes, not files, tasks or your own activity: a migration branches by record state, a feature by actions, permissions, existing state and failures. Separate behaviors from the examples that show them; neither a test count nor a task list gives the map its structure.

Keep three things apart: evidence (observed situations, concrete examples, remaining uncertainty), intent (agreed outcomes, assumptions, open decisions, deferred scope, discarded behaviors with reasons) and demonstration (untested, correctly red, green, refactored, verified). Unknown, absent from a dataset and impossible are different claims, and frequency is not consequence: keep rare but consequential behaviors visible. Never copy sensitive raw records into the map: use safe examples.

Make changes to agreed boundaries conspicuous, an `outcome` event when the outcome changes, and a `revised` event with its reasons when a previously excluded case becomes implemented behavior.

## Working through the behaviors

Work one behavior at a time, with whatever checks the work already calls for (the project's tests, a typecheck, a run of the program), and record what they showed:

- Choose a behavior (`current`), make the change, and record it `green` once a check you ran shows it working, naming the check in its `result`; with no check run, leave it `untested` and say so rather than calling it green.
- A test seen failing is `red`, with what it said.
- Take in discoveries (`discovery`) and choose the next behavior.

A passing check supports a behavior; it doesn't prove general correctness or validate the product decision.

## TDD, when asked for

TDD is opt in: follow these steps only when Switchboard's instructions say to work test first (Settings' "Test first with the behavior map", `behavior_map_tdd`) or the user asks for TDD (or test-first work), and from then on in the conversation until told otherwise.

1. Choose one behavior and express a concrete situation and its expected outcome (`current`).
2. Write one meaningful test, favoring the project's integration or end-to-end approach.
3. Run it and check that it fails for the missing behavior. Setup errors, unavailable dependencies and unrelated timeouts are not a correct red.
4. Record the observed failure (`red`), then implement only enough to pass.
5. Run it, record the observed result (`green`), then refactor and rerun the relevant checks (`refactored`, `verified`).
6. Take in discoveries (`discovery`) and choose the next behavior. Don't batch failing tests ahead of implementation.

Never fabricate a result or mark a whole branch green because one path passed. When a behavior already passes, record that rather than manufacturing a failure. Follow the project's own safeguards and what the user has authorized, restrictions on mocking and remote environments among them. A discovery alone doesn't authorize implementing it.

## Supervision without required participation

Apply the user's corrections to the map and the work without being asked to update it, and stop when told to, recording a `stopped` event and the checkpoint.

Go on by yourself where the next step follows the agreed intent, exposing routine assumptions in the map rather than asking about them. Ask only when a consequential ambiguity or a needed authorization blocks dependent work (a `question` event, `state` `waiting`), and go on with independent work meanwhile. Silence is not approval for an action that needs it.

Record at meaningful moments only: a discovery, a revised decision, a correct red, a green, a verification, a question, a stop. Keep chat updates to the same moments, a line each naming the behavior's id, so the user can glance at the map and look away again.

## Handoff

Keep `checkpoint.md` beside the history: the intended outcome, the agreed boundaries, the current behavior, the latest observed test result, important discoveries, open decisions, the next useful action, and how to reopen the map (`switchboard behavior-map show`, or `M-p`'s "Show this tab's behavior map"), with the relevant checkout and test references and no secrets. When the work ends, record a `finished` (or `stopped`) event, and in the final reply give a short account of what was demonstrated and what remains uncertain, with the history's path.
