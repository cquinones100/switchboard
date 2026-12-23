//! What the core protocol's frontends (src/mux/frontends), the phone app
//! among them, the server's commands on a Claude pane and the macOS app's
//! notifications read of the tabs and do to them, so none depends on another
//! nor on the phone app being built in: reading what a Claude tab's screen
//! asks through `agent::screen` and answering it (`serve`, `protocol`), the
//! places a Claude can be started in (`places`), a Claude pane's screen as
//! it is drawn and the keys pressed there (`screen`), mission control's
//! views and the options of its menus that need no screen of the computer's
//! (`views`, `options`), a Claude's messages (`turns`), the pictures it
//! showed and the ones sent to it (`looks`, `images`, `shown`), the tabs'
//! order (`drawer`), a tab's PR, ticket and note (`tab_views`,
//! `tab_reads`), and the policy for what the phone pushes by itself
//! (`notify`).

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
