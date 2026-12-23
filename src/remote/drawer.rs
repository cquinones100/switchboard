//! The tabs as a frontend of the core protocol is given them (the phone
//! app's drawer, src/mux/frontends/state.rs) and as the phone app's preview
//! makes its own up (`demo::phone`): in the sidebar's own groups and order,
//! so no frontend files a tab apart from the sidebar.

use crate::sidebar::model::{self, Rules, Stage, TabModel};

/// The tabs in the sidebar's groups and order, each with its stage, as no
/// held layout or repository filter places them.
pub fn staged<'a>(tabs: &'a [TabModel], r: &Rules) -> Vec<(Stage, &'a TabModel)> {
    model::grouped(tabs, None, r)
        .into_iter()
        .flat_map(|g| g.tabs.into_iter().map(move |t| (g.stage, t)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::PrState;
    use crate::sidebar::model::tests::{rules, tab};
    use crate::sidebar::model::{MergeState, TabState};

    #[test]
    fn the_tabs_are_in_the_sidebars_groups_and_order() {
        let r = rules();
        let mut shell = tab(1, "tests", TabState::Background);
        shell.background = 1;
        shell.shells = 1;
        let mut queued = tab(2, "queued", TabState::Idle);
        queued.merge = Some(MergeState::Queued);
        queued.position = Some(2);
        queued.pr_state = Some(PrState::Open);
        let waiting = tab(3, "asks", TabState::Waiting);
        let mut flagged = tab(4, "flagged", TabState::Working);
        flagged.pinned = true;
        let tabs = vec![shell, queued, waiting, flagged];
        let staged = staged(&tabs, &r);
        let order: Vec<_> = staged.iter().map(|(s, t)| (s.key(), t.index)).collect();
        assert_eq!(
            order,
            [
                ("needs", 3),
                ("flagged", 4),
                ("monitoring", 1),
                ("queued", 2)
            ],
            "the sidebar's groups, in its order"
        );
    }
}
