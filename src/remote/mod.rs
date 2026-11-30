//! How a remote front-end, the phone app (src/phone), reaches the tabs: one
//! protocol of the server's commands (`protocol`, answered in `serve`),
//! reading what a Claude tab's screen shows through `agent::screen`, the
//! places a Claude can be started in (`places`), and the policy for what
//! the phone pushes by itself (`notify`). The front-end keeps who it
//! answers to (the phone's `guard`) and what it shows.

pub mod notify;
pub mod places;
pub mod protocol;
pub mod serve;
