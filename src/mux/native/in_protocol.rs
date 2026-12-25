//! The core protocol (crates/protocol) holds all the native one says: each
//! of its messages has a place in it, or a line saying what replaces it.

use crate::covered::Covered::{self, Action, At, Instead};
use crate::covered::{check, members};

#[test]
fn every_message_of_the_native_protocol_has_a_place() {
    let mut today = members("src/mux/native/wire.rs", "FromNative");
    today.extend(members("src/mux/native/wire.rs", "ToNative"));
    today.extend(members("src/mux/native/wire.rs", "Data"));
    check(&today, NATIVE);
}

const NATIVE: &[(&str, Covered)] = &[
    ("FromNative.Here", At("Looking.tab")),
    (
        "FromNative.Repositories",
        Instead("nothing yet: only the native app's keys walk the tabs by its filter"),
    ),
    (
        "FromNative.Key",
        Instead(
            "a frontend's own keys, which it does what they do for, or `Input` for a pane's program",
        ),
    ),
    ("FromNative.Program", At("Input.Key")),
    ("FromNative.Paste", At("Input.Paste")),
    ("FromNative.Focus", At("Looking.focused")),
    ("FromNative.Commands", At("Wanted.Offers")),
    ("FromNative.Run", At("FrontendMessage.Run")),
    ("FromNative.Listed", At("FrontendMessage.Run")),
    (
        "FromNative.Picked",
        Instead("nothing yet: the core protocol's runs aren't counted for the habits"),
    ),
    ("FromNative.Notices", At("FrontendMessage.Notifications")),
    (
        "FromNative.Open",
        Instead("the frontend's own tab in front, which `Looking` says"),
    ),
    ("FromNative.Answer", Action("answer")),
    // `answer` with words instead, for a prompt that could be read.
    ("FromNative.Reply", Action("decline-and-say")),
    ("FromNative.Front", Instead("the frontend's own windows")),
    (
        "FromNative.Act",
        Instead("the frontend's own pickers, whose choice goes in `Run` or `Answer`"),
    ),
    (
        "FromNative.Over",
        Instead("the frontend's own boxes: none is sent as cells"),
    ),
    (
        "FromNative.Mission",
        Instead("the frontend's own chosen view and item, an action on one naming it by its id"),
    ),
    (
        "FromNative.Viewing",
        Instead("the frontend's own mission control: which view it shows is its own to know"),
    ),
    (
        "FromNative.View",
        Instead("the frontend's own view, whose keys and menu are its own"),
    ),
    ("ToNative.Hello", At("ServerMessage.Version")),
    (
        "ToNative.Go",
        Instead("the frontend's own tab in front, which its own actions move"),
    ),
    ("ToNative.Show", At("Done.go")),
    ("ToNative.Do", Instead("the frontend's own keys")),
    (
        "ToNative.Look",
        Instead("the `theme` setting, in `Holds.Settings`, and the frontend's own keys"),
    ),
    ("ToNative.Load", Action("go-to-page")),
    ("ToNative.Find", Instead("the frontend's own copy mode")),
    (
        "ToNative.Boxes",
        Instead(
            "the frontend's own menus and lists, from what is offered (`Offer`) and asked (`Question`)",
        ),
    ),
    ("ToNative.Mission", At("Holds.Views")),
    ("ToNative.Clipboard", At("ServerMessage.Clipboard")),
    ("ToNative.Preview", At("ServerMessage.Show")),
    (
        "ToNative.Spotlight",
        Instead("the `mac_spotlight` setting, in `Holds.Settings`"),
    ),
    ("ToNative.TabsChanged", At("Change.Tab")),
    (
        "ToNative.Forget",
        Instead("nothing: a picture is asked for by its id, again when it was let go"),
    ),
    ("ToNative.Keys", Instead("the frontend's own keys")),
    ("ToNative.Commands", At("Holds.Actions")),
    (
        "ToNative.Palette",
        Instead("the frontend's own palette, which its own key opens"),
    ),
    (
        "ToNative.OpenView",
        Instead("the frontend's own mission control, which its own keys open"),
    ),
    (
        "ToNative.CloseViews",
        Instead("the frontend's own mission control, which its own keys close"),
    ),
    ("ToNative.Notice", At("Change.Notification")),
    ("ToNative.Waiting", At("Tab.claude")),
    // The frontend's own view opens on it, by its own key.
    ("ToNative.View", At("Tab.pr")),
    (
        "ToNative.ViewLeft",
        Instead("the frontend's own keys, which it moves itself"),
    ),
    (
        "ToNative.ViewRun",
        Instead("the frontend's own view, whose keys and menu are its own"),
    ),
    ("ToNative.ViewPicture", At("Reply.Picture")),
    ("Data.Picture", At("Reply.Picture")),
    ("Data.Pdf", At("Reply.Picture")),
];
