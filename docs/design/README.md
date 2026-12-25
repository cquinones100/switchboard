# The design of UX 2.0

The boards of the UX 2.0 design, "Switchboard UX", as web pages: each one a screen of the workspace (160 × 45 cells), of Slack or the phone app, or of the native macOS app's windows, with made-up data. GitHub Pages serves them at https://cquinones100.github.io/switchboard/design/, starting from the kit's first board, every page beside a sidebar of them all. Drawn from the boards' sources in [`src/`](https://github.com/cquinones100/switchboard/tree/main/docs/design/src) on 2026-12-25 by the `design-docs` project skill (`.claude/skills/design-docs/`), which writes every page again: a board is changed in its source, never in its page.

## The kit and the index

- [0. The kit: the atoms every board is drawn with](https://cquinones100.github.io/switchboard/design/index.html)
- [0c. The kit's board: columns of cards, one look for PRs, Tickets and Autopilot](https://cquinones100.github.io/switchboard/design/0c.html)
- [0d. The kit: a person, one avatar for Slack, Linear and GitHub, Large beside their words and Small inline](https://cquinones100.github.io/switchboard/design/0d.html)
- [45. Layout: how a view fills a screen of any size, every board being 160 × 45](https://cquinones100.github.io/switchboard/design/45.html)
- [61. A lone pane on your 365 × 91 screen, A: the Work map capped at 165 columns and centered, the spare columns sunken on both sides](https://cquinones100.github.io/switchboard/design/61.html)
- [62. A lone pane on your 365 × 91 screen, B: the Work map capped at 165 columns against the sidebar, the spare columns sunken on its right](https://cquinones100.github.io/switchboard/design/62.html)
- [77. Beside a lone pane on your 365 × 91 screen: what can open in the spare columns, centered there, each a key and a click](https://cquinones100.github.io/switchboard/design/77.html)
- [63. Two panes on your 365 × 91 screen: a tab with Notes beside it splits the whole width, past a lone pane's cap](https://cquinones100.github.io/switchboard/design/63.html)

## The workspace

A tab and what it shows in Claude's place.

- [1. The workspace: the sidebar with notifications, the tab in focus and its views](https://cquinones100.github.io/switchboard/design/1.html)
- [75. A flagged tab (M-f): under Flagged, after Needs you, the flag ⚑ in place of its state's mark](https://cquinones100.github.io/switchboard/design/75.html)
- [2. M-a: straight to what needs you, answered in Claude's own dialog](https://cquinones100.github.io/switchboard/design/2.html)
- [4. Two tabs side by side, as M-\\ drew them before the app took the binding out](https://cquinones100.github.io/switchboard/design/4.html)
- [6. A tab's history](https://cquinones100.github.io/switchboard/design/6.html)
- [12. M-d: the diff in Claude's place](https://cquinones100.github.io/switchboard/design/12.html)
- [13. M-v: the PR in Claude's place](https://cquinones100.github.io/switchboard/design/13.html)
- [224. M-v with a Mermaid diagram that couldn't be drawn: its text as today, and under it one dim line, Not drawn: and why (Mermaid's error with the line of the source it names, the diagram too tall to draw whole, or Chrome needed to draw diagrams); nothing while it is still being drawn, and nothing where the view draws no pictures](https://cquinones100.github.io/switchboard/design/224.html)
- [14. The ticket in Claude's place, its view's actions in the m menu](https://cquinones100.github.io/switchboard/design/14.html)
- [15. M-p: the palette, every command by what it does](https://cquinones100.github.io/switchboard/design/15.html)
- [43. The sidebar filtered to one repository, the rest folded under Other repos](https://cquinones100.github.io/switchboard/design/43.html)
- [44. Filtering the sidebar to a repository: M-p's picker, Every repository to clear](https://cquinones100.github.io/switchboard/design/44.html)
- [56. A build running without blocking: the sidebar's build row, and its steps a click opens](https://cquinones100.github.io/switchboard/design/56.html)
- [57. Back and forward: ← and → first on the sidebar's top line, the mouse over ← naming the tab it goes to](https://cquinones100.github.io/switchboard/design/57.html)
- [58. A right-click on ← or →: the whole trail in a menu, any step one choice away](https://cquinones100.github.io/switchboard/design/58.html)
- [59. The mission control button: ⊞ after ← → on the sidebar's top line, the count that needs you beside it, the mouse over it naming it](https://cquinones100.github.io/switchboard/design/59.html)
- [60. A right-click on ⊞: mission control's views by group, any one a choice away](https://cquinones100.github.io/switchboard/design/60.html)

## Mission control · work

The tabs and where each piece of work stands.

- [3. M-Space: mission control's Tabs: what each tab asks, is doing or did, rather than its screen; a finished tab, loops and reminders too](https://cquinones100.github.io/switchboard/design/3.html)
- [79. A tab waiting for a slot of the queue for heavy work: ◌ in its sidebar row and its card, its place in line](https://cquinones100.github.io/switchboard/design/79.html)
- [5. Landing as a pipeline](https://cquinones100.github.io/switchboard/design/5.html)
- [16. Autopilot as a kanban board, replaced by one naming how its repository lands (194)](https://cquinones100.github.io/switchboard/design/16.html)
- [29. Routines: a prompt of yours on a schedule, run headless with the tools it allows, opening no tab; a run that needed another tool failed](https://cquinones100.github.io/switchboard/design/29.html)
- [30. A new routine: its name, directory, schedule, allowed tools and prompt in one box](https://cquinones100.github.io/switchboard/design/30.html)
- [76. Enter on a routine whose run failed for a tool: allow it and run again, open its session in a tab, or edit it](https://cquinones100.github.io/switchboard/design/76.html)
- [17. Work map, replaced by Reopen (18): every piece of work, with a tab or without](https://cquinones100.github.io/switchboard/design/17.html)
- [18. Reopen: closed tabs, past sessions and worktrees no tab has open, in one view, in place of the Work map](https://cquinones100.github.io/switchboard/design/18.html)
- [71. Enter on a closed tab in Reopen: reopen it, its note, its directory, or forget it](https://cquinones100.github.io/switchboard/design/71.html)
- [72. Enter on a past session in Reopen: resume it, its diff, its PR, or remove its worktree after asking](https://cquinones100.github.io/switchboard/design/72.html)
- [73. Enter on a worktree with no tab in Reopen: open a tab and resume its Claude, its diff, lazygit, or remove it after asking](https://cquinones100.github.io/switchboard/design/73.html)
- [74. Enter on Reopen's folded merged worktrees: show them, or remove them all after asking](https://cquinones100.github.io/switchboard/design/74.html)

## Mission control · code

PRs, tickets and CI.

- [10. PRs as a board, the description beside it, replaced by Landing in the board (195)](https://cquinones100.github.io/switchboard/design/10.html)
- [19. Tickets as a board, the ticket beside it](https://cquinones100.github.io/switchboard/design/19.html)
- [20. CI: every run, failures first, replaced by what each run means for landing (196)](https://cquinones100.github.io/switchboard/design/20.html)

## Mission control · day

The calendar, reminders, Slack and what came in.

- [9. Calendar: the day as a timeline, the event beside it](https://cquinones100.github.io/switchboard/design/9.html)
- [28. Reminders: every tab's reminder on a month, the months ahead under it](https://cquinones100.github.io/switchboard/design/28.html)
- [21. Slack: what is new for you, by section as Slack's sidebar lists them; the section one row per thread, the chosen thread whole beside it](https://cquinones100.github.io/switchboard/design/21.html)
- [53. Slack relay: which messages reach you, and where](https://cquinones100.github.io/switchboard/design/53.html)
- [22. Inbox: Linear's notifications](https://cquinones100.github.io/switchboard/design/22.html)
- [23. Notifications: the sidebar's, whole, replaced by notifications by source (115)](https://cquinones100.github.io/switchboard/design/23.html)
- [11. Several views at once](https://cquinones100.github.io/switchboard/design/11.html)

## Mission control · system

Spend, processes, settings and keys.

- [24. Usage: spend, limits and requests](https://cquinones100.github.io/switchboard/design/24.html)
- [25. Resources: what each tab's processes take](https://cquinones100.github.io/switchboard/design/25.html)
- [80. Resources: each kind of slot, how many are held, by which tab and for how long, and who waits in order](https://cquinones100.github.io/switchboard/design/80.html)
- [26. Settings: every option by category, your files' too](https://cquinones100.github.io/switchboard/design/26.html)
- [27. Keys: every binding, yours over the defaults](https://cquinones100.github.io/switchboard/design/27.html)

## Proposal: mission control · factory

- [87. Factory: Spend, every dollar today, Claude's, Codex's, the hidden Haiku's and CI's, against a budget that pauses autopilot](https://cquinones100.github.io/switchboard/design/87.html)
- [88. Factory: a tab over its hourly limit, its row's menu (and its notification's): open it, pause it, or pause autopilot and every routine](https://cquinones100.github.io/switchboard/design/88.html)
- [89. Factory: Limits, when the 5-hour and weekly limits run out at today's pace, the services' rate limits and every request](https://cquinones100.github.io/switchboard/design/89.html)
- [90. Factory: Landing, the lock and its queue now, then how landings, review loops and CI went this week](https://cquinones100.github.io/switchboard/design/90.html)

## Moving between mission control's views

Five ways to show its groups and views, to pick one.

- [64. Mission control's views with Settings' "Keep the tabs sidebar in mission control" off: while it is open, the sidebar lists its groups and views](https://cquinones100.github.io/switchboard/design/64.html)
- [65. With "Keep the tabs sidebar in mission control" on: mission control's own column of groups and views, the tabs sidebar beside it](https://cquinones100.github.io/switchboard/design/65.html)
- [66. Dropped: one row, the group you are in open with its views, the others folded to what needs you](https://cquinones100.github.io/switchboard/design/66.html)
- [67. Dropped: a home screen, a tile for every view saying what it would show, Enter opening one](https://cquinones100.github.io/switchboard/design/67.html)
- [68. Dropped: a path for a bar, and M-Space again opening every view in a box to type into](https://cquinones100.github.io/switchboard/design/68.html)

## Notes

Items, the tabs working them and their plans.

- [7. Notes, each item showing the tab working it](https://cquinones100.github.io/switchboard/design/7.html)
- [8. A note item's plan, and its choice, beside it](https://cquinones100.github.io/switchboard/design/8.html)
- [69. Notes' list: Recent first, the last 8 notes opened, then Folders opening on Notes, no All Notes or tags](https://cquinones100.github.io/switchboard/design/69.html)
- [70. All 20 › under Recent, a click or Enter: every note opened lately, the last 20, in the finder's box](https://cquinones100.github.io/switchboard/design/70.html)
- [83. Notes draws a Mermaid block as its diagram while the cursor is outside it: subgraphs boxed with their title on the edge, one too wide cut with ›, a pie kept as code](https://cquinones100.github.io/switchboard/design/83.html)
- [84. The cursor in a Mermaid block shows its code to edit; the Format menu's Show diagram code keeps the note's diagrams as code until Show diagrams](https://cquinones100.github.io/switchboard/design/84.html)
- [85. A note another tab has open: read-only here, the bar naming that tab with Go to it lit, the toolbar dim, ✎ in the list and the sidebar, a tip the first time](https://cquinones100.github.io/switchboard/design/85.html)
- [86. Once the other tab lets go: the note becomes editable in place, a green line saying so, the cursor and toolbar back](https://cquinones100.github.io/switchboard/design/86.html)

## Boxes

The dialogs the views open, each over its view.

- [31. M-j: mission control opened as a picker on the Work map, a row per open tab](https://cquinones100.github.io/switchboard/design/31.html)
- [32. Several views at once, from any view's m menu: which views, their order and layout](https://cquinones100.github.io/switchboard/design/32.html)
- [33. Finding a key, from the Keys view's m menu: press it to find its binding](https://cquinones100.github.io/switchboard/design/33.html)
- [34. Setting or changing a tab's reminder: when, typed or picked, and what for](https://cquinones100.github.io/switchboard/design/34.html)
- [35. Autopilot's settings: a form moved with Tab, what each row does said under or beside it, saved with M-↵ beside Pause, Stop and More…](https://cquinones100.github.io/switchboard/design/35.html)
- [36. Working on a note's item: its repository, the branch it lands on, or autopilot's queue](https://cquinones100.github.io/switchboard/design/36.html)
- [54. Enter in any mission control view: the chosen item's actions in a menu, here a calendar event's](https://cquinones100.github.io/switchboard/design/54.html)
- [55. m in any mission control view: the view's own actions in a menu, here Calendar's](https://cquinones100.github.io/switchboard/design/55.html)
- [78. M-F: search everything, a chip per source to search, its count once it answers](https://cquinones100.github.io/switchboard/design/78.html)
- [91. M-F with the chosen result previewed beside the results: its place, then 5 lines each side of the match, the match lit; under the results in a narrow box](https://cquinones100.github.io/switchboard/design/91.html)

## Core and extras

What a newcomer starts on and turns on.

- [37. Extras: each bundle one switch, with what it adds and what it needs](https://cquinones100.github.io/switchboard/design/37.html)
- [38. Core only: the workspace as a newcomer first sees it](https://cquinones100.github.io/switchboard/design/38.html)
- [39. Core only: mission control's Tabs, its views Work and System alone](https://cquinones100.github.io/switchboard/design/39.html)
- [40. The first run: switchboard setup ends by naming the extras](https://cquinones100.github.io/switchboard/design/40.html)
- [41. Switchboard's first open: one tab of Claude, and the welcome tip](https://cquinones100.github.io/switchboard/design/41.html)
- [42. A tip suggesting an extra the first time it fits: a tab's Claude opens a PR](https://cquinones100.github.io/switchboard/design/42.html)

## Slack on a phone

The relay's DM, threads and Home tab.

- [46. Slack on a phone: the DM, the welcome and each tab's thread header, its alerts kept in its thread](https://cquinones100.github.io/switchboard/design/46.html)
- [47. A tab's thread on a phone: a permission prompt answered with buttons](https://cquinones100.github.io/switchboard/design/47.html)
- [48. The Home tab on a phone, grouped as the sidebar](https://cquinones100.github.io/switchboard/design/48.html)
- [49. A tab's screen, opened from Home](https://cquinones100.github.io/switchboard/design/49.html)
- [50. Proposed: Home with Next, the desktop's state colors and today's usage](https://cquinones100.github.io/switchboard/design/50.html)
- [51. Proposed: landing in the tab's thread, queue-and-clean's steps and its push question as buttons](https://cquinones100.github.io/switchboard/design/51.html)
- [52. Proposed: autopilot's settings as a Slack form that also starts it](https://cquinones100.github.io/switchboard/design/52.html)
- [81. Proposed: autopilot on the Home tab, working, paused by you and paused by its spend limit, edited in place](https://cquinones100.github.io/switchboard/design/81.html)
- [82. Proposed: jump from Home to a tab's thread, its name and a Thread › button opening it at the newest message](https://cquinones100.github.io/switchboard/design/82.html)

## Autopilot's queue outside the note

- [92. Beside a lone pane: a new row, Autopilot's queue, opening the tab's repository's queue in the spare columns](https://cquinones100.github.io/switchboard/design/92.html)
- [93. The queue as a pane right of the tab: To do across every repository in the order autopilot takes them, each item's repository, and Done with its Done line](https://cquinones100.github.io/switchboard/design/93.html)
- [94. Enter on a queued item: make its choice, open its plan, work on it now, move it, what it waits on, park it, copy its ID](https://cquinones100.github.io/switchboard/design/94.html)
- [95. Move…: the item lifts and follows the arrows or a drag; Enter puts it down, Esc puts it back](https://cquinones100.github.io/switchboard/design/95.html)
- [96. Waits on…: every open item in every queue, a switch each, in place of After: lines](https://cquinones100.github.io/switchboard/design/96.html)
- [97. Make its choice…: the plan's question and options as its note words them, the recommended one first](https://cquinones100.github.io/switchboard/design/97.html)
- [98. Mission control's Autopilot from every repository's queue: each card its ID, place and repository, Parked under the board, Landed with its Done line](https://cquinones100.github.io/switchboard/design/98.html)
- [99. A plan note is the item: its bar names its ID, place, holds and what it needs, Enter opening the queue's menu; ticking an option makes the choice](https://cquinones100.github.io/switchboard/design/99.html)
- [100. Slack's Home tab lists the queue, an overflow menu on each item, and Make its choice… as a form](https://cquinones100.github.io/switchboard/design/100.html)
- [101. Autopilot's settings across every repository: their order, which it takes from first, each one's switch, cap of tabs and spend limit beside the shared ones, and Add a repository…](https://cquinones100.github.io/switchboard/design/101.html)
- [102. Enter on a repository in autopilot's settings: move it, turn it off, its cap, its spend limit, where it lands, its queue](https://cquinones100.github.io/switchboard/design/102.html)
- [103. Moving a repository while autopilot runs: Next up rearranged across the queues as it is put down](https://cquinones100.github.io/switchboard/design/103.html)
- [104. Add a repository… in autopilot's settings: your repositories not yet in it, or a folder; it joins last, on, with a cap and spend of its own](https://cquinones100.github.io/switchboard/design/104.html)

## The diff's totals

- [105. M-d with the whole change's totals at the head of its file list, as GitHub's PR header: files, lines added and deleted, five cells shared out by them](https://cquinones100.github.io/switchboard/design/105.html)
- [106. The diff's file list filtered by path with /: the totals count only the files left, of how many in all](https://cquinones100.github.io/switchboard/design/106.html)

## Proposal: replying from the slack view

- [107. Enter on a Slack item with Settings' "Reply from the Slack view" on (off by default): the replies that apply, each naming where it goes, and Dismiss every message shown last while the section shows more than one row](https://cquinones100.github.io/switchboard/design/107.html)
- [108. The reply box: where it goes, the message it answers quoted, what you type, Send and Cancel](https://cquinones100.github.io/switchboard/design/108.html)
- [225. The reply box with @ typed after a space: the workspace's people listed under the cursor, filtered by display name, real name and handle, best match first, the chosen row lit; an earlier pick, @Ben, kept as one piece in the accent and sent as his member ID](https://cquinones100.github.io/switchboard/design/225.html)
- [109. Send asks first, naming the destination, \[Y/n\]; nothing is sent before a yes](https://cquinones100.github.io/switchboard/design/109.html)
- [110. Sent: the reply in the thread pane as yours, marked sent, the thread's count up by one](https://cquinones100.github.io/switchboard/design/110.html)

## Boxes beside a lone pane

- [111. Beside a lone pane, a box about the tab (here M-u's links picker) drawn as a pane: the spare columns' full height, a header line naming it and the tab, the rule at the pane's edge its only border, no shadow; M-p, M-F and the pickers stay in the middle](https://cquinones100.github.io/switchboard/design/111.html)
- [112. A notification while the links picker is beside a lone pane: raised in the middle of the whole screen with its shadow, as every message, question and notification is; the pane beside dims and keeps its place](https://cquinones100.github.io/switchboard/design/112.html)

## Autopilot's blocked column

- [113. Autopilot's Blocked column: an item held by an After: line on an open item stands between Next and Working, its card naming each item it waits on, the mark of where that one stands and its tab's number; drawn only while any is blocked](https://cquinones100.github.io/switchboard/design/113.html)
- [114. Enter on a blocked card: a choice per item it waits on leads its menu, going to the tab working it or, with none, opening its plan](https://cquinones100.github.io/switchboard/design/114.html)

## Notifications by source

- [115. Notifications by where they come from: a heading per source (its view, else its app) with its count, the sources ordered by their newest; a source of more than 5 split by channel, repository, tab or routine; a folded source its heading alone; the headings in the keycaps' place](https://cquinones100.github.io/switchboard/design/115.html)
- [116. Enter on a source's heading: fold it, or dismiss every notification of it the sidebar shows, after asking](https://cquinones100.github.io/switchboard/design/116.html)
- [117. The sidebar's notifications, one line a source: its mark, its name, its count and its newest one's words; Enter opens the Notifications view on that source](https://cquinones100.github.io/switchboard/design/117.html)

## The diff's buttons and its own settings

- [118. The diff's row of buttons as the kit draws Switchboard's own: bold in the accent on the panel surface between rounded ends, on the chosen surface under the mouse or reached by Tab](https://cquinones100.github.io/switchboard/design/118.html)
- [119. switchboard-diff run alone: its own header, and a Settings button before Close (also M-m) that it has only when standalone](https://cquinones100.github.io/switchboard/design/119.html)
- [120. The diff's own settings view (M-m, or Settings lit): its options as Switchboard's Settings rows draw them](https://cquinones100.github.io/switchboard/design/120.html)

## The diff's story as a map

- [121. In Map mode, M-d opens on the story as a map: a box a chapter, the goal at the top, an arrow from each to what it builds on, dashed where the code can't confirm the link, read chapters marked, the stories' tab bar over it](https://cquinones100.github.io/switchboard/design/121.html)
- [122. A chapter opened on its own map: the functions, types and tables it adds or changes, an arrow from each to what it uses, over its files and hunks; Enter on a thing goes to its hunk](https://cquinones100.github.io/switchboard/design/122.html)
- [123. A hunk a second chapter can't be read without, shown whole there under a dim also in chapter 5 line that goes to its home; its file listed in both chapters](https://cquinones100.github.io/switchboard/design/123.html)
- [124. The stories' tab bar on Side work: what the main story can be read without, its own map; Loading outlines a thread of its own; \[s \]s or a click between them](https://cquinones100.github.io/switchboard/design/124.html)
- [125. Files mode, today's diff unchanged: the Map / Files switch leading the row of buttons on Files (g m and g f too), the diff opening in the mode used last](https://cquinones100.github.io/switchboard/design/125.html)

## Proposal: which note is the tab's

- [126. Which note is this tab's (M-e with none): a new note named for the tab, or for what is typed, first and chosen, or Open when that note is there; every note newest first with its age, at most three suggestions above under a label, and typing keeps the matches newest first, written matches before scattered ones](https://cquinones100.github.io/switchboard/design/126.html)

## A tab following several prs

- [127. A tab following every PR its session opens: the current one's number first in its label, +2 after its name, each PR's state under it in the sidebar, M-v naming which of them it shows](https://cquinones100.github.io/switchboard/design/127.html)
- [128. Its card in the Tabs view: the current PR's number in its title, its PRs under what it is doing, the current one first, each one's repository when not the tab's and where it stands](https://cquinones100.github.io/switchboard/design/128.html)
- [129. Show another of this tab's PRs (M-v's and M-d's menus, M-p): a picker as every list is, each PR's repository, title and state, the current one marked; Enter makes the chosen one current](https://cquinones100.github.io/switchboard/design/129.html)

## Marks for review loop and queue-and-clean

- [130. Marks for the sidebar's Review loop and Queue-and-clean groups, three options beside today's shared spinner: A turning (◐ and △▲), B still (◎ and ⏏), C still (⌕ and ⇡), each in a row and its group header](https://cquinones100.github.io/switchboard/design/130.html)

## The pr and ticket conversations in boxes

- [131. The PR view's conversation in boxes, as GitHub draws it: the author's avatar beside a box a comment, its header bar naming who, what and when, a line down the side joining them; a bot's long body folded; a review comment with its line of code; the checks, reviewers and files beside it](https://cquinones100.github.io/switchboard/design/131.html)
- [132. The same at 80 columns: no panel, its facts one line under the head; the avatar Small in each box's header bar, the line down the side at the boxes' left](https://cquinones100.github.io/switchboard/design/132.html)
- [133. The ticket view (M-i) with the same atom: the description as its first box, each comment in its own, a reply inside its thread's box; sub-issues and the facts beside it as before](https://cquinones100.github.io/switchboard/design/133.html)

## The map across the whole width

- [134. Map mode with no chapter list: the map, the stories' strip and the chosen chapter's text across the whole width; the strip names how many of the story's chapters are read, and In the files only as a chip at its right opening Files mode on those files](https://cquinones100.github.io/switchboard/design/134.html)

## One story, its threads as chapters

- [135. A change told as one story: its threads the chapters in the strip, the goal's first, each with how many of its pages are read; the map the chosen chapter's pages, the goal on chapter 1's top page; \]c \[c moves between chapters](https://cquinones100.github.io/switchboard/design/135.html)
- [136. Files mode in the same words: the list by chapter, then page, then file; In the files only under them; the diff headed by its chapter and page](https://cquinones100.github.io/switchboard/design/136.html)

## The story in chapters as built

- [137. As built (for review): Map mode, the chapters strip with the read tally, the chapter's pages as Mermaid's square boxes numbered within the chapter, the goal page last in number, the legend, then the chosen page with its links, why and a dashed link's note; keys only, no buttons](https://cquinones100.github.io/switchboard/design/137.html)
- [138. As built: Tab on the strip, a chapter other than the goal's shown (Side work), its pages and why the chapter is apart; ←→ chapter, Esc back to the map](https://cquinones100.github.io/switchboard/design/138.html)
- [139. As built: Files mode, the list by chapter, page and file under the story's totals, In the files only under them, the diff headed by its chapter and page](https://cquinones100.github.io/switchboard/design/139.html)

## A diff built for understanding

- [140. The diff opens on what changes: Before and After in plain words, then how it gets there, a line on why each step; an outline in reading order down the side in place of the graph](https://cquinones100.github.io/switchboard/design/140.html)
- [141. Reading down the column: each page a section, its claim in a sentence, what was decided and instead of what, what to watch, then its hunks inline, tests folded last](https://cquinones100.github.io/switchboard/design/141.html)
- [142. What runs, in the order it happens, over the column: each step a box naming its page, the page being read lit; h/l along it](https://cquinones100.github.io/switchboard/design/142.html)

## The chosen card, plain to see

- [143. The chosen card plain to see in the Tabs view: every card's edge the plain rule, its group's tone left to its mark and state words; the chosen card's edge in the accent, its top edge a solid accent bar with its mark, number, name and state dark on it](https://cquinones100.github.io/switchboard/design/143.html)

## The story view side by side

- [144. Board 141's reading column with a page's hunks side by side, as Files mode lays them out, old left and new right with their lines paired; the 30-column outline beside it, the prose still 88 columns wide, the hunks across the column's whole width](https://cquinones100.github.io/switchboard/design/144.html)
- [145. The same page narrower: each side would be under 60 columns, so the hunks fall back to one column, the old lines then the new, marked − and +](https://cquinones100.github.io/switchboard/design/145.html)

## The diff for understanding as built

- [146. The Story view as it was, replaced by the diff in one view (204): its row of buttons at the top with ← → (H L) for back and forward, the Story / Map / Files switch, What runs always over the column, side-by-side hunks; the outline not greyed while the column has the keys](https://cquinones100.github.io/switchboard/design/146.html)
- [147. The Map view as it was, replaced by the diff in one view (204): a third view, switched to from the Story view on the same chapter and page](https://cquinones100.github.io/switchboard/design/147.html)
- [148. The Files view as it was, replaced by the Diff view (204): its list at full strength while the diff has the keys](https://cquinones100.github.io/switchboard/design/148.html)

## Proposal: how it gets there, how and why

- [149. How it gets there says how and why: under each step's title a How naming the code that does the work and in what order, and a Why of one clause on the problem it fixes; the pages that only test folded into one Tested line](https://cquinones100.github.io/switchboard/design/149.html)

## Notes' toolbar from the kit

- [157. Notes' toolbar drawn with the kit's button, on the dark and light themes: at rest, under the mouse, lit while the cursor is in that style (bold, two styles, a heading) or while what it opens is in front (⋯), and faint while read-only](https://cquinones100.github.io/switchboard/design/157.html)

## Proposal: the diff as a talk, read outside in

- [159. The diff's story as a talk, its opening slide at the Gist zoom: the change in a sentence, one example from its tests before and after, and the flow it takes through the change, each step it passes lit with the example's value on the way](https://cquinones100.github.io/switchboard/design/159.html)
- [160. Zoomed in to Flow: the same flow over each step's How and Why, the example's value at each, the step to read closely flagged, and what needs no reading (a rename, formatting, generated types) folded to a line](https://cquinones100.github.io/switchboard/design/160.html)
- [161. Zoomed in to Steps, step 2's slide, its column 135 wide: its claim, event 42 going in and coming out, where it sits in the flow, and its hunk side by side, a new file's old side a sunken gap, each margin note a row of its own under its line (◀, past the line numbers, across both sides); the notes folded under it. Under 121 columns the hunk is one column, notes beside where they fit](https://cquinones100.github.io/switchboard/design/161.html)
- [162. Zoomed in to Code on step 2: its notes open (decided, instead of what, what to watch), every hunk of the step side by side with its margin notes on rows of their own, and the test the example comes from, edited: its case lit on both sides, the old line beside each lit new one and the deleted statement inside the case lit too, the cases outside it dim; an added test lights only its new side](https://cquinones100.github.io/switchboard/design/162.html)
- [163. The opening slide when no test in the change gives an example: it says so rather than make one up, and the flow shows its steps without values](https://cquinones100.github.io/switchboard/design/163.html)

## The diff in one view

- [204. The diff in one view, opened: the case for the change (the problem today, before and after for the person using it, the plan as the change's one figure, a box a chapter, the example's values on its arrows, why, instead of what, what to watch) over its first chapter, the figure shrunk to a strip under its title with the chapter lit, every hunk counted in the totals and the outline, Also changed and Tests last, t jumping to a hunk's test, generated files named as left out; Story or Diff the only switch](https://cquinones100.github.io/switchboard/design/204.html)

## Proposal: when the diff was read

- [211. The diff's read stamp: when the change on the screen was read and HEAD's commit then, at the footer's right (or the row of buttons' in easy mode), and the case's last line saying when the story was told and at which commit, the same change in the faint tone when that commit isn't the one read](https://cquinones100.github.io/switchboard/design/211.html)
- [212. The diff out of date, in easy mode's row of buttons: the branch moved on since the diff was read, so the read stamp's place says Out of date: now d4e5f6a · R reads it again in the warning tone, until R reads it again or HEAD moves back; a commit from the history shows neither](https://cquinones100.github.io/switchboard/design/212.html)

## Proposal: a chapter's parts set apart

- [215. A chapter's parts set apart as GitHub sets a PR's apart (recommended): each section a header bar the column's width on the raised surface, its title bold at the left and its count at the right; Decided, Instead and Watch as Markdown alerts, a bar at the left in each one's tone with its icon and title; a rounded border only round a container, here the schema's tables; a blank row between sections; the heading row, claim, How and Why as today](https://cquinones100.github.io/switchboard/design/215.html)
- [216. The same chapter scrolled into its files: the Files bar pinned to the column's top while its section scrolls, and the file being read keeping its header under it inside its container, as GitHub keeps a file's header; each file's hunks in a rounded border, a blank row between files](https://cquinones100.github.io/switchboard/design/216.html)
- [217. Every section in a full box: the chapter's heading a bar on the raised surface with the strip under it, the claim, How and Why in a box of their own, Decided, Instead and Watch as today's labeled lines in the next, then the schema, each title on its box's top edge and its count at the edge's right, the boxes a blank row apart](https://cquinones100.github.io/switchboard/design/217.html)
- [218. The comparison scrolled into its files: the Files box's top edge pinned to the column's top with its title and count, its sides down the column, and each file a box nested inside it, the file being read keeping its header under the Files edge](https://cquinones100.github.io/switchboard/design/218.html)
- [219. The chosen mix, scrolled to where the schema ends and the files begin: Decided, Instead and Watch and the schema each in a full box as board 217 draws them, the box's top edge pinned while it scrolls; the files under a header bar as board 216 draws them, each file's hunks in a rounded border of their own, so no box holds another](https://cquinones100.github.io/switchboard/design/219.html)
- [220. The case set apart as a chapter is: its title a header bar with the whole change counted at the right; Problem, Example (its test at the edge's right) and Decision (Why, Instead and Watch) each in a full box; For you and the plan's figure, which draw boxes of their own, under a header bar instead, so no box holds another; a plan with no flow a numbered list in a box titled The plan; the parts a blank row apart, each drawn only when it has something in it](https://cquinones100.github.io/switchboard/design/220.html)
- [228. When it runs, the Story view's chapter right after the case: what one to three commands printed on the merge base and on the branch, run by the tab's Claude from the menu; each run a box titled with its command, its exit statuses at the edge's right, its why, its output diffed by line side by side, and a line for each pair of images, whose menu shows the two in the side panel; under its header the commits it ran on, out of date once the branch moves on; with nothing run, one line saying what fills it and no entry in the outline](https://cquinones100.github.io/switchboard/design/228.html)

## Proposal: a chapter's schema as tables

- [208. A chapter's schema changes as tables, before its hunks: a table per entity with whether it is added, changed or dropped, its columns with type, constraints and one clause on why the change needs each, added green and dropped red, what no hunk states as not shown, a column with no why as no reason given in yellow, each index or unique constraint a row under its columns; a dropped table with no columns listed shows none](https://cquinones100.github.io/switchboard/design/208.html)
- [209. The same chapter scrolled to the figure under its tables: a box per table, added ones in the accent, one no chapter adds dim as existing, a dropped one red; an arrow per reference with its columns and on-delete rule (on delete not shown when no hunk states it), two from one table and two into one each drawn, a removed one red; the chapter's hunks under it](https://cquinones100.github.io/switchboard/design/209.html)
- [210. The same chapter in a column too narrow for four columns: column, type and constraints on the row, its why wrapped on the lines under it, never cut; the references listed instead of the figure, as the Markdown copy lists them](https://cquinones100.github.io/switchboard/design/210.html)

## Proposal: a tab's status set by hand

- [158. A tab's status set by hand, from Set its status… in its menu: every group a tab can be in, by the sidebar's names and in its order, the one it is in marked; Let Switchboard decide first while a status you set holds, naming where Switchboard would file it; in the sidebar the tab carries the kit's set by you chip and what Switchboard still reads, which takes it back once it changes](https://cquinones100.github.io/switchboard/design/158.html)

## Proposal: a tab waiting on another

- [205. A tab waiting on another: under Waiting on a tab, right after Needs you, ahead of Build failing, Flagged and a status you set; each row naming the tabs it waits on (after 12, after 12, 15) over its own state; its Enter menu with Wait on another tab… and Stop waiting on tab N for each](https://cquinones100.github.io/switchboard/design/205.html)
- [206. Waiting on a tab first on the Tabs view's shelf: each line its tab's own mark, after and the tabs it waits on in the group's tone, then its sentence; the tab waited on saying how many wait on it](https://cquinones100.github.io/switchboard/design/206.html)
- [207. Wait on another tab… (its Enter menu, M-p's Make this tab wait on another…): the other open tabs by number and name, where each stands, the tab itself, the ones it already waits on and those done left out; a choice that would make a loop refused in Switchboard's message](https://cquinones100.github.io/switchboard/design/207.html)

## Proposal: can it merge, in the pr view

- [150. M-v with M-m folded in, a PR with merge conflicts: the verdict a chip after the PR's state in its head, conflicts first, its reasons a dim line under the head; the panel's Checks split into required and optional](https://cquinones100.github.io/switchboard/design/150.html)
- [151. A PR in the merge queue: the chip names the queue, the line under the head its place and what the queue is doing, which settles the rest; its checks passed and its review approved in the panel](https://cquinones100.github.io/switchboard/design/151.html)
- [152. A PR ready to merge: the chip in green, the line under the head no conflicts, every required check passing and its review approved](https://cquinones100.github.io/switchboard/design/152.html)
- [153. A branch with no PR: M-v shows its CI on the commit GitHub has for it, the verdict first, each check, and whether this tab's HEAD is ahead of it, behind it or elsewhere](https://cquinones100.github.io/switchboard/design/153.html)
- [154. m on board 150's PR: the view's menu gains See the failing checks and, while it has conflicts, Type /resolve-conflicts into this tab's Claude; M-m is gone](https://cquinones100.github.io/switchboard/design/154.html)
- [155. Before a view key beside a narrow lone pane: the PR (M-v) in the spare columns, Claude's pane capped at its width, the focus in it](https://cquinones100.github.io/switchboard/design/155.html)
- [156. M-d then: the diff closes the PR and takes the side panel at Diff's share, Claude's pane where it was, narrowed to the rest; M-i, M-e, M-u, lazygit, the checks and a CI log take it the same way, and M-d again leaves the columns empty](https://cquinones100.github.io/switchboard/design/156.html)

## Proposal: choose a picture beside a pane

- [170. Pictures beside a narrow lone pane with one chosen: a click chooses a picture in place of closing them and gives them the keys, the tab's pane greyed; the chosen one's card in the accent, the one under the mouse lit; the bottom line says the keys that work, h, Esc and M-g each giving the keys back to the tab's pane at their left](https://cquinones100.github.io/switchboard/design/170.html)
- [171. The chosen picture's menu, from Enter, Space or a right click: Open in Finder, Open in Preview, Copy its path, Close the pictures; Esc gives the keys back with the pictures still up](https://cquinones100.github.io/switchboard/design/171.html)
- [221. M-g brings back the pictures a tab showed once they have closed: every file switchboard look showed in it over several looks, newest first, a file shown again moved to the front, at most 30, one gone from disk left out, beside the narrow lone pane with the newest chosen and holding the keys; j and k move the choice, h, Esc or M-g give the keys back; with none kept M-g says No pictures shown in this tab yet.](https://cquinones100.github.io/switchboard/design/221.html)

## Proposal: the phone app

- [164. The phone app's drawer: every Claude tab in the sidebar's groups, Needs you first, swiped in from the left as Discord's channels are; a Web Push naming the tab alone when it starts waiting; dimmed with the last states when the computer can't be reached](https://cquinones100.github.io/switchboard/design/164.html)
- [165. A tab's channel on the phone: its recent turns as messages, the newest at the bottom over the composer, a tool run as one dim line, what Claude is doing over the composer, a NEW rule over what you haven't seen, long turns folded](https://cquinones100.github.io/switchboard/design/165.html)
- [166. The prompt card on the phone: the question under Claude's newest turn, each option a button with its words; a permission with Claude Code's three answers; several questions at once, a chip each; folded to what you answered](https://cquinones100.github.io/switchboard/design/166.html)
- [167. The phone's composer: + kept dim for what comes later, the field naming the tab; typing, sent and marked from the phone; while a question waits, what you type goes as your own answer](https://cquinones100.github.io/switchboard/design/167.html)
- [168. Pairing a phone: its first visit shows a code, typed in the workspace's box (or switchboard phone pair) naming the device, so a stray Enter can't pair it; once it matches, the phone opens on the drawer](https://cquinones100.github.io/switchboard/design/168.html)
- [169. The phone app's refused page: a device not listed, someone else on the tailnet, a pairing refused, a phone revoked; naming neither the computer nor what it checks, the first two alike, why kept for the log and the Notifications view](https://cquinones100.github.io/switchboard/design/169.html)

## Proposal: searching the phone's drawer

- [173. The phone's drawer searched as you type: a search box under the header keeps the tabs whose number, name, repository, branch or what they are doing hold every word, the matches lit, in their groups, an empty group dropped; × clears it, and No tab matches when none do](https://cquinones100.github.io/switchboard/design/173.html)

## Proposal: the phone's prompt choices explained

- [172. The phone's prompt card with each choice's explainer behind an info button: an i beside every choice that has one, its own tap target; a tap shows the explainer under the choice and a second hides it, while a tap on the choice still answers](https://cquinones100.github.io/switchboard/design/172.html)

## Proposal: images from the phone

- [174. Images from the phone's photo library sent to a tab's Claude: + opens the library, several chosen at once; they wait as thumbnails over the field, each with an × to drop it; a message is images, words or both; in the channel a sent message shows its images as thumbnails, and a tap shows one whole](https://cquinones100.github.io/switchboard/design/174.html)

## Proposal: a tab's menu on the phone

- [175. A tab's menu in the phone's drawer, from a long press on its row: Mark seen on a finished tab and Close tab; Close tab asks Close tab <n> <name>? \[Y/n\] first, Close as yes before No, and the closed tab leaves the drawer](https://cquinones100.github.io/switchboard/design/175.html)

## Proposal: a tab's reminder from the phone

- [176. Remind me in a tab's menu in the phone's drawer: Remind me after Mark seen and before Close tab opens a sheet at the foot, When (the workspace's five times, each with its clock time, or one typed) and What for; the row then says ⏰, the time left and the note; on a tab with a reminder the menu offers Clear the reminder first and the sheet is Change the reminder; a time the server can't read is refused in the workspace's words, the sheet kept open](https://cquinones100.github.io/switchboard/design/176.html)

## Proposal: a message from another tab on the phone

- [182. A message from another tab in a tab's channel on the phone: what another tab's Claude sent this one, before Claude's reply to it, under the sending tab's number in its hue and its name, with an avatar color of its own; a tab since closed reads Another tab; two tabs' messages in a row each keep their header](https://cquinones100.github.io/switchboard/design/182.html)

## Proposal: the phone app's kit

- [184. The phone app's kit: every control 44 pt (icon buttons 44 × 44, buttons and fields 44 high pills), chips 24, rows 56, header 48, boxes and cards radius 12, pictures 6, type 16 and 12; today's mismatched sizes beside it; a drawer and a channel drawn from the kit alone](https://cquinones100.github.io/switchboard/design/184.html)

## Proposal: mission control's views on the phone

- [185. Mission control's views in a panel the phone app opens from its right edge, as the drawer of tabs opens from its left, with no button on the screen, and from Mission control in a channel's ⋯ menu: a swipe in shows Landing, Autopilot, PRs, CI and Notifications with what needs you counted; a tap on one shows its items in its groups; a tap on an item opens its menu, less what needs the computer's screen](https://cquinones100.github.io/switchboard/design/185.html)
- [186. PRs and CI in the phone's right panel: the PR board's columns as groups, CI's runs with what fails first; a failing run's menu leads with Start a CI loop…, and an option ending in … asks first, \[Y/n\], Yes lit at the right](https://cquinones100.github.io/switchboard/design/186.html)
- [187. Notifications in the phone's right panel, each view's own menu from ⋯ in its head (m's actions over all it shows), Mission control first in a channel's ⋯ menu, which slides the panel in as the swipe does, and the toast that says the first time where the panel is](https://cquinones100.github.io/switchboard/design/187.html)

## Proposal: a tab's sheet on the phone

- [197. A tab's sheet on the phone, from a long press on its row in the drawer: three quarters of the screen high, the tab's last turn as its channel draws it (live while it works, a question it asks ending it) above the options board 175's menu had, fixed at its foot; a tap on the turn opens the channel, Close tab still asks first](https://cquinones100.github.io/switchboard/design/197.html)

## Proposal: stepping over a prompt's questions on the phone

- [188. A prompt of several questions on the phone: the card's head lists the questions as steps, the one shown lit and each answered one with ✓, Submit last; ‹ and › step back and forward as ← and → do in Claude Code, a tap on a name steps to it; going back shows the answer given, and Submit reviews every answer](https://cquinones100.github.io/switchboard/design/188.html)

## Proposal: a tab's own views on the phone

- [189. A tab's own views on the phone: a swipe left from a channel's right edge opens a full-screen panel on the first the tab has of its PR, its ticket and its note (the note only while phone_tab_note is on, off by default), each read only as the computer's view draws it, the PR and ticket read again on the computer as they open, a read that didn't happen saying so in a dim line under the head; ‹ goes to the list of views, which gains the tab's section above mission control's](https://cquinones100.github.io/switchboard/design/189.html)
- [190. The list of views with a tab's section: a tab with none of PR, ticket or note says so; from the drawer, with no tab in front, mission control's views alone; a tab's section lists only what it has; a PR's or ticket's ⋯ menu reads it again at once](https://cquinones100.github.io/switchboard/design/190.html)

## One way to land per repository

- [191. How each repository lands, in Settings' Repositories: one way each, its check that the way is set up, when a tab there is done, and a repository with none set landing nothing until you choose](https://cquinones100.github.io/switchboard/design/191.html)
- [192. Choosing how a repository lands: Switchboard's merge queue, GitHub's merge queue, GitHub's auto-merge or a merge service, each through a PR, the one set marked; what the chosen way does, when a tab is done, what it never does and what it needs; what is landing finishes the old way](https://cquinones100.github.io/switchboard/design/192.html)
- [193. Landing, a section per repository and landing way, a way set before staying while its PRs are still in its queue, the header naming the way and when a tab there is done, that way's steps as columns, every way ending in landed and cleaned up](https://cquinones100.github.io/switchboard/design/193.html)
- [194. Autopilot naming how its repository lands, a Landing card where it is in that way, Landed the PRs merged and cleaned up, the chosen card saying when it is done](https://cquinones100.github.io/switchboard/design/194.html)
- [195. PRs, Merge queue become Landing, each card saying where it is in its repository's queue (a train of Switchboard's, a place in GitHub's), the pane naming the way](https://cquinones100.github.io/switchboard/design/195.html)
- [196. CI saying what each run means for landing in its repository's way, a train of Switchboard's merge queue listed by the PRs it tests](https://cquinones100.github.io/switchboard/design/196.html)

## Proposal: autopilot on the phone

- [198. Autopilot on the phone, option A: a summary (on or paused, tabs at once, spend against its limit, when it will be done) with Pause over its columns, what needs you first, each folding at a tap on its head](https://cquinones100.github.io/switchboard/design/198.html)
- [199. Autopilot on the phone, option B: a slim summary over a board of columns swiped sideways a column at a time, a strip of their names and counts to tap, Pause in ⋯](https://cquinones100.github.io/switchboard/design/199.html)
- [200. Autopilot on the phone, option C: a summary card with Pause at the top of one list grouped by column, what needs you first, Resume asked first and a limited state in red](https://cquinones100.github.io/switchboard/design/200.html)

## Proposal: what stopped, in the sidebar

- [201. Option A: what stopped, on the sidebar's top line: after the tab count and the ☕ a red ● and how many stopped, in place of / filter; drawn here under the mouse, the line after the buttons naming them joined by commas, cut to fit; a click opens board 203; nothing while all is well](https://cquinones100.github.io/switchboard/design/201.html)
- [202. Option A with the sidebar hidden: the red ● and the problems at the right end of the tab header's first line, in place of the M-a hint, cut to fit](https://cquinones100.github.io/switchboard/design/202.html)
- [203. Option A's Health box, from a click on the mark, the palette or its Tab stop: one row per problem, as the mark says it, and where to look; the row under the mouse lit, Esc to close](https://cquinones100.github.io/switchboard/design/203.html)

## Proposal: the story's habits

- [213. The story's habits: once the story is told, a look through the repository finds per chapter what an AI-written change tends to do, each under the chapter's watch line in its sunken block, Repeats, Shorter or Departs with one sentence and each place it names as path:line, a click and a Tab stop lit under the mouse opening that file at that line in the code view beside the diff; the case's count under Watch, and Could be cut in the outline after Also changed](https://cquinones100.github.io/switchboard/design/213.html)
- [214. Could be cut in the column: the hunks the look for habits calls unneeded and matched whole, after Also changed (last before Tests with none), each under its file with the look's reason as its note; a hunk matched in part or more than once stays in its chapter, a test in Tests, and nothing is changed](https://cquinones100.github.io/switchboard/design/214.html)

## Proposal: removing a worktree as its tab closes

- [222. Closing a tab in a worktree whose work hasn't landed: the close question offers Close the tab (chosen as it opens), Close and remove the worktree, and Cancel, then lists the programs running in its panes, the worktree's path and what removing it would lose, its branch kept; drawn with the cursor moved down to the removal](https://cquinones100.github.io/switchboard/design/222.html)
- [223. The same question when nothing would be lost but GitHub couldn't be checked for a merged PR, said under the options](https://cquinones100.github.io/switchboard/design/223.html)

## Proposal: a key for the behavior map

- [226. The top bar with M-m Map after M-h History, in a tab that has a behavior map: a key and a click; under the screen, the same row with M-m lit while the map is open](https://cquinones100.github.io/switchboard/design/226.html)
- [272. The top bar with M-g Pictures after M-h History, and after M-m Map in a tab that has a behavior map: a key and a click; under the screen, the same row with M-g lit while the tab's pictures are in the side panel, where M-g puts them in place of whatever it showed](https://cquinones100.github.io/switchboard/design/272.html)
- [227. The empty side panel's hints with a Behavior map row, in a tab that has one: its key and a click, lit under the mouse](https://cquinones100.github.io/switchboard/design/227.html)

## Proposal: the browser view as a browser

- [229. The browser view's address bar: C-l or a click edits it, the input atom in the header with what Enter does at its right (go, or search DuckDuckGo, Settings' browser_search), its keys on a line under it; at rest ← → ↻, the address with the page's title, the zoom chip off 100% and ×, each lit under the mouse, a click and a Tab stop](https://cquinones100.github.io/switchboard/design/229.html)
- [230. The browser view's find in page (C-f): a box at the page's top right, the count of matches at the input's right, Enter and S-Enter stepping through them, the current one in the accent; and the view's menu (a right click on the header, or S-F10), every action of its keys a choice: the address, find, copy, paste, zoom in, out and back to 100%](https://cquinones100.github.io/switchboard/design/230.html)

## Proposal: the native app

- [231. The native macOS app's main window: the server's cells, the sidebar and the tab's header among them, in the font you pick (its size makes the cell, its ligatures join) under a macOS title bar the color of what is below it; a pane scrolled back rests between two rows, with macOS's own scroller, and is greyed while another has the keys](https://cquinones100.github.io/switchboard/design/231.html)
- [232. The native app's side panel with pictures (switchboard look): each an image at the display's scale in a card, its name over it, the chosen one ringed in the accent while the panel has the keys, the tab's pane greyed; ••• opens its menu, as Enter does, and ✕ closes the panel](https://cquinones100.github.io/switchboard/design/232.html)
- [233. The native app's side panel with a PDF, in macOS's own PDF view: its pages one under another, scrolled and zoomed by the trackpad, the page in front counted in the bar, the tab's pane greyed while the PDF has the keys](https://cquinones100.github.io/switchboard/design/233.html)
- [234. The native app's side panel with a page, a web view in place of Chrome's pictures of one: back, forward, reload, the address with the page's title, the zoom while it is off 100%, and ✕ in its bar, as the browser view's header has them (229), with ••• added for the view's menu (230), its text selected as any Mac page's, the tab's pane greyed while the page has the keys](https://cquinones100.github.io/switchboard/design/234.html)
- [235. A menu in the native app, here a waiting tab's from a right click on its row, what it asks above its answers and peeking first, as in the terminal: a popover pointing at what it is about, nothing dimmed behind it, the chosen option filled with the accent, a command's key at the right in the Mac's marks, / going to its filter; the arrows, j and k, Enter and Esc as in every menu](https://cquinones100.github.io/switchboard/design/235.html)
- [236. A question in the native app: a sheet from the window's title bar, the window dimmed behind it, what it would act on listed under it; Enter or y is Yes, the filled button at the right, and Esc, n or closing it is No](https://cquinones100.github.io/switchboard/design/236.html)
- [237. The palette in the native app (M-p, ⌘P): a popover in the middle of the window, what you type at its top with the count, every command with its tags dim and its key in the Mac's marks (⌘ for M-, moved off a key macOS keeps, so M-Space is ⌃⇧⌘Space), the chosen one whole under the list](https://cquinones100.github.io/switchboard/design/237.html)
- [238. Mission control in the native app, a window of its own: its views in a source list grouped Work, Code, Day and System with what each holds, greyed while the view has the keys, and the view in front (Tabs) under a toolbar with its filter (/) and its actions (•••, or m)](https://cquinones100.github.io/switchboard/design/238.html)
- [239. A mission control view with a pane beside it in the native app, PRs: the source list, the board of columns, and the chosen PR's description in a third column whose edge drags](https://cquinones100.github.io/switchboard/design/239.html)
- [240. A tab torn out into a window of its own: its header and its pane, with no sidebar; in the main window's sidebar its row keeps its state's mark and carries ⧉ at its right edge, and choosing it brings that window forward](https://cquinones100.github.io/switchboard/design/240.html)
- [241. The native macOS app's icon: a window with the sidebar's tabs, a pane and a prompt, in the phone app's colors](https://cquinones100.github.io/switchboard/design/241.html)

## Proposal: the mac app's own look

- [242. The Mac app's main window in a look of its own: the system's font, colors and materials, only what is inside a pane a terminal's; the pane with the keys ringed in the accent and the tab in front grey meanwhile; what Claude asks a card over its pane, answered with 1 to 3, Return or Esc](https://cquinones100.github.io/switchboard/design/242.html)
- [243. The same window in light mode, as macOS switches it](https://cquinones100.github.io/switchboard/design/243.html)
- [244. A tab's menu from the Mac app's sidebar: what Claude asks first, then the tab's own actions, each with its key where it has one; the menu has the keys, so its chosen option is filled with the accent and the tab's row, in the accent until it opened, is grey](https://cquinones100.github.io/switchboard/design/244.html)
- [245. Option held in the Mac app: every button that has one wears the key that presses it, until Option is let go](https://cquinones100.github.io/switchboard/design/245.html)
- [246. The Mac app's palette: every action by what it does, its group, and its key where it has one, the Mac's own on Cmd (⌘T, ⌘W, ⌘F) and the terminal's on Option](https://cquinones100.github.io/switchboard/design/246.html)
- [247. An action that needs more, in the Mac app: one form drawn from what the server says it needs, the choices for the field with the keys under it; ⌘Return starts it, Esc cancels](https://cquinones100.github.io/switchboard/design/247.html)
- [248. A question before something risky, in the Mac app: a sheet naming what would end, one on screen in another frontend included; Return is yes, at the right, red for what it ends and ringed in the accent since it has the keys, and Esc is no](https://cquinones100.github.io/switchboard/design/248.html)
- [249. Mission control in the Mac app: its views in a source list, the tabs as cards in columns by what they are doing, the chosen one ringed; Return opens its actions, as in every view, and M the view's menu](https://cquinones100.github.io/switchboard/design/249.html)
- [250. Mission control's PRs in the Mac app: the list grouped by what each waits on, the chosen PR read beside it; Return opens what can be done to it, replaced by a kanban board (270)](https://cquinones100.github.io/switchboard/design/250.html)
- [251. A tab's PR in the Mac app, in Claude's place: its description, comments and open review threads read down the pane, each in a box Tab goes to and Return opens the menu of, its checks (required apart from optional), reviewers and files beside them; when it was read in its bar, and M its menu](https://cquinones100.github.io/switchboard/design/251.html)
- [252. A tab's ticket in the Mac app: its description, comments with their replies and sub-issues, beside its facts, PRs, related tickets and links; a GitHub issue has its state, assignees, labels and milestone there](https://cquinones100.github.io/switchboard/design/252.html)
- [253. The PR beside a narrow lone Claude, in the side panel: too narrow for a column of facts, so they follow the conversation; its menu open on M, what can't be done now left out](https://cquinones100.github.io/switchboard/design/253.html)
- [254. Mission control's Autopilot in the Mac app: a column per stage with its count, each item a card with its tab, its issue, what it is doing and a progress bar; the summary line in the toolbar, and the chosen item's issue as its web page beside the board](https://cquinones100.github.io/switchboard/design/254.html)
- [255. Mission control's Tickets in the Mac app: a column per state, each ticket a card with its ID, priority, title, assignee and the tab on it, the week's closed ones under them, and the chosen ticket beside as the app's ticket view draws it (252)](https://cquinones100.github.io/switchboard/design/255.html)
- [256. Mission control's Routines in the Mac app: a table with a row per routine, its schedule, last and next run and a switch that pauses it, the week's runs under it, and the chosen one's prompt, tools, runs and last output beside](https://cquinones100.github.io/switchboard/design/256.html)
- [257. Mission control's Reopen in the Mac app: closed tabs, past sessions and worktrees with no tab in a source list, a table of the chosen section with when each closed and where it worked, searched from the toolbar; Return opens the chosen one's actions, reopening it first](https://cquinones100.github.io/switchboard/design/257.html)
- [258. Mission control's CI in the Mac app: runs grouped by repository, a branch a row with its status symbol, checks and how long it took, a failing one's jobs under it, and the chosen failing job's log beside, scrolled to the line that says why](https://cquinones100.github.io/switchboard/design/258.html)
- [259. Mission control's Landing in the Mac app: a section per repository naming how it lands, each train a box with its CI's progress and its PRs in order, what each waits on at its right, and the chosen PR's steps and checks beside](https://cquinones100.github.io/switchboard/design/259.html)
- [260. Mission control's Calendar in the Mac app: the day as a timeline with its events at their times and now in red, one you haven't answered outlined, and the chosen event beside with its Join button, your reply, who is going, its agenda and your work on it](https://cquinones100.github.io/switchboard/design/260.html)
- [261. Mission control's Reminders in the Mac app: every tab's reminder as Reminders lists them, its words, when it is due and its tab, overdue ones first in red, the month with their days beside them, and the chosen one's tab with its last turn](https://cquinones100.github.io/switchboard/design/261.html)
- [262. Mission control's Notifications in the Mac app: grouped by source as Notification Center stacks them, each with its source's symbol, title, words and age, a folded source a stack, and the chosen one's item beside as the view it came from shows it](https://cquinones100.github.io/switchboard/design/262.html)
- [263. Mission control's Inbox in the Mac app: Linear's notifications as Mail lists messages, who, the ticket, what happened and when, unread ones dotted, and the chosen one's ticket beside as the app's ticket view draws it (252), its new comment marked](https://cquinones100.github.io/switchboard/design/263.html)
- [264. Mission control's Slack in the Mac app: three columns as Slack's own app has them, the sections with their counts, the chosen section's threads with who is in them and how many replies are new, and the chosen thread with its messages, pictures and a reply box](https://cquinones100.github.io/switchboard/design/264.html)
- [265. Mission control's Usage in the Mac app: the day's spend drawn with Swift Charts, a bar a quarter hour stacked by tab, by service or by session as the control over it says, the limits as gauges and the requests by service under it, and a table of the chosen section beside](https://cquinones100.github.io/switchboard/design/265.html)
- [266. Mission control's Resources in the Mac app: a table as Activity Monitor's, a row per tab opened to its processes with their CPU, memory and tab, sorted by a click on a column's name, the computer's totals and the builds holding a slot under it, and the chosen process's details beside](https://cquinones100.github.io/switchboard/design/266.html)
- [267. Mission control's Settings in the Mac app: the categories and your own files in a sidebar as System Settings has them, and the chosen category's options as a form of switches, pop-up menus and fields, each option's description under it](https://cquinones100.github.io/switchboard/design/267.html)
- [268. Mission control's Keys in the Mac app: every key with what it does, its tags and the part it belongs to, searched from the toolbar and written in the Mac's own symbols, the groups in a source list, and the chosen key with how often you press it beside](https://cquinones100.github.io/switchboard/design/268.html)
- [269. Mission control's Work map in the Mac app: each repository joined to its branches, their PRs and the tabs they are open in, on a canvas you pinch to zoom and drag to pan, the chosen node ringed with the line that leads to it, and its details beside](https://cquinones100.github.io/switchboard/design/269.html)
- [270. Mission control's PRs in the Mac app, in place of the list (250): a column each for Draft, In Review, Changes Asked, Approved and Landing with its count, each PR a card with its number, checks, title and tab, the week's merged ones under them, and the chosen PR's description beside](https://cquinones100.github.io/switchboard/design/270.html)
- [271. Each tab's color in the Mac app: its number in the sidebar a pill filled with the color, readable over the row in front, the chosen one and the one under the mouse, and the header of the tab in front tinted with it under a band of the color whole; in dark and light, with tab_colors soft and vivid](https://cquinones100.github.io/switchboard/design/271.html)
- [273. The Mac app's workspace at three densities, one under the other: today's, A at the terminal's with a tab on two lines of 32 pt, and B in between with a tab on two lines of 38 pt; the sidebar, the tab's header and two panes, and under each how many tabs and terminal rows fit](https://cquinones100.github.io/switchboard/design/273.html)
- [274. The Mac app's mission control at the same three densities, side by side in a row a view: Tabs, PRs and Autopilot in front, their cards holding what they hold today, and under each how many cards a column fits](https://cquinones100.github.io/switchboard/design/274.html)
- [275. The Mac app's boxes at the same three densities: the palette, a tab's menu, a question and a message, and under each how many options fit](https://cquinones100.github.io/switchboard/design/275.html)

## Other boards

- [183. Settings' This computer: the settings that depend on the computer (whether a service is used here, what runs on one computer only, the hardware) listed first under a heading of their own and still in their own categories, every row of one carrying a this computer chip; a service off until it has worked here says so in its default](https://cquinones100.github.io/switchboard/design/183.html)
