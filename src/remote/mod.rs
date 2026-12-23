//! How a remote front-end, the phone app (src/phone), reaches the tabs: one
//! protocol of the server's commands (`protocol`, answered in `serve`),
//! reading what a Claude tab's screen shows through `agent::screen`, the
//! places a Claude can be started in (`places`), a Claude pane's screen as
//! it is drawn and the keys pressed there (`screen`), and the policy for what
//! the phone pushes by itself (`notify`). The front-end keeps who it
//! answers to (the phone's `guard`) and what it shows.
//!
//! And what the phone app and the core protocol's frontends
//! (src/mux/frontends) both read of the tabs and do, so neither depends on
//! the other nor on the phone being built in: mission control's views and
//! the options of its menus that need no screen of the computer's
//! (`views`, `options`), a Claude's messages (`turns`), the pictures it
//! showed and the ones sent to it (`looks`, `images`, `shown`), and a tab's
//! row, its PR, ticket and note (`drawer`, `tab_views`, `tab_reads`).

pub mod drawer;
pub mod images;
pub mod looks;
pub mod notify;
pub mod options;
pub mod places;
pub mod protocol;
pub mod screen;
pub mod serve;
pub mod shown;
pub mod tab_reads;
pub mod tab_views;
pub mod turns;
pub mod views;
