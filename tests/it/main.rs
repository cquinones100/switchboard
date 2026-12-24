// The integration tests, one binary: each file a module, so cargo links one
// test binary rather than one per file. Run one file's tests with
// `cargo test --test it <name>::`. The tests that change the process's
// environment (tests/day.rs, tests/integrations.rs, tests/update.rs) are
// binaries of their own, since `set_var` here would race every other test.

#[path = "../common/mod.rs"]
mod common;

mod agent;
mod app_notices;
mod apply_actions;
mod autopilot;
mod awake;
mod batch_tabs;
mod behavior_map;
#[cfg(feature = "browser")]
mod browser;
mod by_hand;
mod claude_here;
mod claude_reply;
mod claude_rules;
mod codex_review;
#[cfg(feature = "coordinator")]
mod coordinator;
mod demo;
mod design_docs;
mod diff;
mod files;
mod frontends;
mod graphics;
mod guard_hooks;
mod header;
mod headless;
mod health;
mod land_lock;
mod lazygit_beside;
mod leak_check;
mod leave_worktree;
mod leftovers;
mod links;
mod mission;
mod mission_links;
mod mission_nav;
mod mux;
mod native;
mod native_boxes;
mod native_views;
mod notes_workspace;
mod notify;
mod nvim;
mod one_copy;
mod persist;
#[cfg(feature = "phone")]
mod phone;
mod pr_risk;
#[cfg(feature = "routines")]
mod routines;
mod setup;
mod sidebar;
mod skill_path;
mod slack_send;
mod slots;
mod sources;
mod stand_ins;
mod tab_beside;
mod tab_digits;
mod tab_numbers;
mod tab_prs;
mod tab_waits;
mod tabs;
mod try_;
mod ui;
mod update_main;
mod upgrade;
mod usage;
mod view_again;
mod view_beside;
mod views;
mod wait_ci;
mod wait_deploy;
mod walkthrough;
mod watch_note;
mod work_keys;
mod worktree_sweep;
mod worktrees;
mod wt_jump;
mod wt_revive;
