//! The settings Switchboard took out because each only kept an older
//! behavior reachable, each with what the workspace now always does in its
//! place: listed once here, where both `switchboard` and the diff read it,
//! so each drops them from a settings file of its own (`drop_removed`) and
//! `switchboard setting` names one as removed.

use serde_json::{Map, Value};

/// Each removed setting's key, with what the workspace now does.
pub const REMOVED: &[(&str, &str)] = &[
    (
        "sidebar_panel",
        "the sidebar is drawn on a shade of its own",
    ),
    (
        "sidebar_enter_menu",
        "Enter or Space on a tab's row in the sidebar opens its menu (on a group's heading they fold it)",
    ),
    (
        "note_by_precedence",
        "M-e shows the note linked to the tab, else an autopilot tab's plan or note, else the one shown last",
    ),
    ("reopen_tab_key", "M-T reopens the tab closed most recently"),
    (
        "one_claude_per_tab",
        "a second Claude started in a tab moves to a tab of its own",
    ),
    (
        "sidebar_half_page",
        "C-d, C-u and the wheel scroll the sidebar half a screen",
    ),
    (
        "sidebar_wrap",
        "moving up and down in the sidebar wraps around",
    ),
    (
        "sidebar_select",
        "v or a Shift-click in the sidebar selects several tabs",
    ),
    (
        "sidebar_resize",
        "a drag of the sidebar's edge or the pane resize keys resize it",
    ),
    ("tab_status_by_hand", "a tab's menu offers Set its status…"),
    (
        "sidebar_repo_filter",
        "M-p can filter the sidebar to a repository",
    ),
    (
        "diff_ready_needs_you",
        "a tab whose diff's story finishes while you're away goes under Needs you",
    ),
    ("needs_notices", "M-a's walk ends at the notifications"),
    ("walk_build_failing", "M-a's walk visits Build failing tabs"),
    ("idle_walk", "M-A goes to the next idle tab"),
    (
        "tab_back_forward",
        "M-{ and M-} go back and forward through the tabs and views you visited",
    ),
    (
        "history_skips_passing",
        "a tab or view passed through in under a second isn't a step of the history",
    ),
    ("pane_arrows", "M-arrows move between panes"),
    ("ctrl_w_panes", "C-w then h, j, k or l moves between panes"),
    (
        "close_tab_from_claude",
        "M-w in a tab's Claude or lone pane asks to close the tab",
    ),
    (
        "menu_mouse",
        "a click takes a menu's option and a right click opens an item's menu",
    ),
    (
        "boxes_near_click",
        "a box a click opens appears beside the click",
    ),
    (
        "tab_focus",
        "Tab and Shift-Tab move through what can be clicked",
    ),
    (
        "hover_highlight",
        "what a click would press lights under the mouse",
    ),
    (
        "mission_nav_follow",
        "moving through mission control's list of views brings each to the front",
    ),
    (
        "scroll_bars",
        "lists, views and panes with more than fits have a scroll bar",
    ),
    (
        "resize_side_panes",
        "the pane beside a mission control board resizes by drag and the pane resize keys",
    ),
    (
        "link_opening_message",
        "opening a link says where it is going",
    ),
    (
        "notice_list",
        "moving onto a notification in the sidebar brings the Notifications window to the front",
    ),
    (
        "notice_to_tab",
        "a notification's menu offers Send it to a tab and Open a tab for it",
    ),
    (
        "send_to_tab_submits",
        "Send it to a tab sends the words; Paste it into a tab pastes them",
    ),
    (
        "notice_shows_in_view",
        "a notification's menu leads with Show it in its view while that view is shown",
    ),
    (
        "notices_grouped",
        "notifications are grouped by where they come from",
    ),
    (
        "new_notes",
        "a note written for you shows in the sidebar's notifications until read",
    ),
    (
        "pr_notices",
        "the sidebar tells you when your PRs merge, are approved or start failing",
    ),
    ("spare_hints", "the side panel lists what the pane can open"),
    (
        "views_beside_narrow_pane",
        "views open in the side panel beside a narrow lone pane",
    ),
    (
        "boxes_beside_narrow_pane",
        "a box about the tab opens in the side panel beside a narrow lone pane",
    ),
    (
        "images_beside_pane",
        "switchboard look shows pictures in the side panel where they fit",
    ),
    (
        "pictures_menu",
        "a click on a picture beside a pane chooses it and gives it the keys",
    ),
    (
        "tab_opens_beside",
        "a new tab opens its PR, ticket or note in the side panel where there is room",
    ),
    (
        "tab_title",
        "M-p, the sidebar's i and a tab's menu show the tab's full title",
    ),
    (
        "tab_age",
        "tab headers and cards show how long each tab has been open",
    ),
    ("tab_prs", "a tab follows every PR its session opens"),
    ("name_new_tabs", "M-t and M-n ask what to call the tab"),
    (
        "copy_reply",
        "M-y copies the latest reply of the tab's Claude",
    ),
    ("search_arrows", "the arrows reach M-S-f's chips"),
    ("search_preview", "M-S-f's box previews the chosen result"),
    (
        "palette_learn",
        "M-p puts what you picked before for the same words first",
    ),
    ("palette_button", "a ⌘ Commands button opens M-p"),
    (
        "prompt_links",
        "M-p's link commands list the links you gave Claude",
    ),
    (
        "conversation_media",
        "M-p's image command lists the files Claude named",
    ),
    (
        "pane_commands_read_note",
        "M-p's link, picture and tab commands read the tab's note too",
    ),
    (
        "code_view",
        "M-p can open a file from the pane in the side panel",
    ),
    ("diff_order", "M-d lists files in reading order"),
    (
        "diff_story_progress",
        "M-d's cover shows the story's progress",
    ),
    (
        "diff_uncommitted",
        "M-d's diff includes uncommitted changes",
    ),
    (
        "diff_list_wide",
        "M-d's file list opens wide enough for its longest path",
    ),
    (
        "diff_list_resize",
        "M-d's file list resizes by drag and the pane resize keys",
    ),
    (
        "diff_story_pages",
        "M-d's story is read in its Story view, ]p and [p stepping through the branch's commits",
    ),
    (
        "diff_story_map",
        "M-d tells the story in chapters, in a Story view beside the plain Diff",
    ),
    (
        "diff_story_notes",
        "M-d's Story view shows the story's note over each change",
    ),
    (
        "view_cursor",
        "the PR, ticket, link and project views have a Vim cursor",
    ),
    (
        "view_box_keys",
        "the PR and ticket views fold long comments and act on a comment's box",
    ),
    (
        "ticket_picker",
        "M-i with no ticket found lists tickets to choose from",
    ),
    (
        "notes_resize",
        "Notes' list and plan resize by drag and the pane resize keys",
    ),
    ("notes_per_tab", "M-e opens a Notes app in each tab"),
    ("notes_hide_sidebar", "Notes beside a tab hides its sidebar"),
    (
        "notes_palette",
        "M-p lists Notes' commands with Notes in front",
    ),
    (
        "notes_ctrl_v_image",
        "Ctrl-V in a note pastes the clipboard's image",
    ),
    ("notes_images", "images in a note are drawn"),
    (
        "notes_mermaid",
        "Mermaid blocks in a note are drawn as diagrams",
    ),
    ("notes_recent", "Notes' sidebar shows recent notes"),
    ("notes_item_chips", "checklist items show chips"),
    ("notes_toolbar", "a toolbar shows over each note"),
    (
        "picture_full_size",
        "Enter on a note's picture shows it full size",
    ),
    (
        "note_tab_beside",
        "opening a note's tab shows the note in that tab's own Notes, opened beside it when it has none",
    ),
    (
        "wt_item_preview",
        "wt's list of a note's items shows the chosen item whole",
    ),
    (
        "ask_tab_note",
        "M-e on a tab with no note asks which note is its",
    ),
    (
        "statusline_context",
        "Claude's status line shows how full the context is",
    ),
    (
        "wtpr_prompt",
        "wtpr's Claude first says where the PR stands",
    ),
    (
        "apply_after_landing",
        "queue-and-clean offers to apply a landed change",
    ),
    (
        "upgrade_after_update",
        "switchboard update offers to restart on the new release",
    ),
    (
        "review_parallel",
        "codex-review runs three reviewers a round",
    ),
    ("phone_close_tabs", "the phone app can close tabs"),
    ("phone_new_tab", "the phone app can open tabs"),
    ("phone_views", "the phone app shows mission control's views"),
    (
        "phone_tab_views",
        "the phone app shows a tab's PR and ticket, and its note while \"A tab's note on the phone\" is on",
    ),
    ("phone_haptics", "the phone app buzzes"),
    ("phone_mermaid", "the phone app draws Mermaid diagrams"),
    (
        "assets_from_checkout",
        "a build from a clone reads its assets from the clone",
    ),
    (
        "build_before_restart",
        "Restart Switchboard on the latest main builds first",
    ),
];

/// What the workspace now does in place of a removed setting, by its key.
pub fn removed(key: &str) -> Option<&'static str> {
    REMOVED.iter().find(|(k, _)| *k == key).map(|(_, now)| *now)
}

/// The removed settings whose value still means something, as the value
/// of the setting that now decides it: `diff_order` off kept the diff
/// from sending anything to Claude, so it reads as `diff_story` off.
const READ_AS: &[(&str, bool, &str)] = &[("diff_order", false, "diff_story")];

/// The removed settings whose off kept an older build from sending
/// anything to Claude, which a home made for an older build (a sealed try
/// of a checkout from before they went) still writes off.
pub const OFF_FOR_OLDER_BUILDS: &[&str] = &["diff_order", "diff_story_notes"];

/// Takes every removed setting out of a settings file's object; whether
/// it held any. One `READ_AS` names becomes the setting it names whatever
/// that said, so the diff still sends nothing.
pub fn drop_removed(settings: &mut Map<String, Value>) -> bool {
    for (old, value, now) in READ_AS {
        if settings.get(*old) == Some(&Value::Bool(*value)) {
            settings.insert(now.to_string(), Value::Bool(*value));
        }
    }
    let before = settings.len();
    settings.retain(|key, _| removed(key).is_none());
    settings.len() != before
}

/// Takes out the removed settings read as `key` (`READ_AS`), as `key` is
/// set, leaving the others, so a file left for a later migration still
/// takes the new value.
pub fn drop_read_as(settings: &mut Map<String, Value>, key: &str) {
    for (old, _, now) in READ_AS {
        if *now == key {
            settings.shift_remove(*old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_setting_is_dropped_and_the_rest_kept() {
        let mut settings = serde_json::json!({ "menu_mouse": false, "theme": "light" })
            .as_object()
            .unwrap()
            .clone();
        assert!(drop_removed(&mut settings));
        assert_eq!(
            Value::Object(settings.clone()),
            serde_json::json!({ "theme": "light" })
        );
        assert!(!drop_removed(&mut settings), "nothing left to drop");
        assert!(REMOVED.iter().all(|(_, now)| !now.is_empty()));
        let mut quiet = serde_json::json!({ "diff_order": false })
            .as_object()
            .unwrap()
            .clone();
        assert!(drop_removed(&mut quiet));
        assert_eq!(
            Value::Object(quiet),
            serde_json::json!({ "diff_story": false }),
            "still sends nothing"
        );
        let mut over = serde_json::json!({ "diff_order": false, "diff_story": true })
            .as_object()
            .unwrap()
            .clone();
        drop_removed(&mut over);
        assert_eq!(
            Value::Object(over),
            serde_json::json!({ "diff_story": false }),
            "diff_order off wins, as the story needed both"
        );
    }
}
