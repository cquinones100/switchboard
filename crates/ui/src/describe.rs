//! A box as data, for a program that draws it itself (the macOS app, as
//! native popovers and sheets) rather than in cells: what it holds and what
//! is chosen, as the box has them now. The box goes on deciding what a key
//! does, so its keys are still given to it (`Overlay::key`); what a mouse
//! does comes as an `Act` on the rows described, since the box drew no cells
//! to find a click by.
//!
//! `Overlay::described` gives it for the boxes every program shares (a
//! menu, a question, a list to pick from, a message); one that gives none
//! is drawn in cells wherever it shows.

use serde::{Deserialize, Serialize};

use crate::field::Field;

/// The most rows of a list described at once: those around the chosen one,
/// as a list may hold a repository's files.
pub const MOST_ROWS: usize = 400;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Described {
    Menu(Menu),
    Question(Question),
    List(List),
    Message(Message),
}

/// What the mouse does to a box described, its rows by their place in the
/// whole list shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    /// The choice goes to a row, or a message is scrolled to it.
    Go(usize),
    /// A row is taken, as Enter on it takes it.
    Take(usize),
    /// A question's answer.
    Yes,
    No,
    /// Closed with nothing chosen: a click outside it, or its close button.
    Close,
}

/// What is typed in a box, and how many characters its cursor is after.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Typed {
    pub text: String,
    pub cursor: usize,
}

impl Typed {
    pub fn of(field: &Field) -> Typed {
        let text = field.text();
        Typed {
            text: text.to_string(),
            cursor: text[..field.cursor()].chars().count(),
        }
    }
}

/// A label and what it says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    pub words: String,
}

impl Fact {
    pub fn new(label: &str, words: &str) -> Fact {
        Fact {
            label: label.into(),
            words: words.into(),
        }
    }

    pub fn all(rows: &[(String, String)]) -> Vec<Fact> {
        rows.iter().map(|(l, w)| Fact::new(l, w)).collect()
    }
}

/// A heading and the facts under it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub heading: String,
    pub facts: Vec<Fact>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Menu {
    pub title: String,
    /// Text above the options.
    pub body: String,
    /// What is typed in its search, while it is open.
    pub search: Option<Typed>,
    /// How many options it has, searched or not.
    pub of: usize,
    /// The options shown.
    pub options: Vec<MenuRow>,
    /// The chosen one's place among them; past the last for the close
    /// button.
    pub chosen: usize,
    /// What the chosen option is.
    pub about: Option<About>,
    /// Lines under the options, whichever is chosen.
    pub under: Vec<Fact>,
    pub foot: Option<Fact>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuRow {
    /// The heading over it, when it is the first under one.
    pub heading: Option<String>,
    pub label: String,
    /// The key that takes it, unless the menu shows none.
    pub key: Option<char>,
    pub aside: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    /// What a yes acts on.
    pub list: Vec<String>,
    /// What Enter takes.
    pub chosen: Answer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Yes,
    No,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub title: String,
    /// What it asks for, before anything is typed.
    pub prompt: String,
    pub typed: Typed,
    /// Lines under what is typed.
    pub header: Vec<String>,
    /// How many rows match, of how many.
    pub matched: usize,
    pub of: usize,
    /// The place of the first row given among those that match.
    pub first: usize,
    pub rows: Vec<ListRow>,
    /// The chosen row's place among those that match.
    pub chosen: usize,
    /// The chosen row's text whole, and whether it goes beside the rows
    /// rather than under them.
    pub preview: String,
    pub beside: bool,
    /// What Enter does where it says so, and its keys besides the arrows
    /// and Esc.
    pub keys: Vec<Fact>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRow {
    pub text: String,
    /// The characters of `text` that match what is typed.
    pub matches: Vec<u32>,
    pub tags: String,
    pub key: String,
    /// Shown but never taken; `heading` as one over the rows after it.
    pub off: bool,
    pub heading: bool,
    pub marked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub text: String,
    /// Each line of its list: a commit's hash, empty for none, and words.
    pub list: Vec<Fact>,
    /// How many of its rows are scrolled past, and the most that can be:
    /// none for one that fits the screen, as last drawn.
    pub top: usize,
    pub last: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Key, KeyCode, Mods};
    use crate::overlay::{Outcome, Overlay, Step};
    use crate::{Look, MenuOption, PickItem};

    fn press(to: &mut dyn Overlay, key: &str) -> Step {
        to.key(Key::parse(key).unwrap(), &Look::default())
    }

    #[test]
    fn a_menu_says_its_options_and_follows_its_keys_and_the_mouse() {
        let sections = vec![
            ("Here".into(), vec![MenuOption::new("Go to it").key('o')]),
            (
                "Away".into(),
                vec![MenuOption::new("Close it").unshown_key('x')],
            ),
        ];
        let mut menu = crate::Menu::sections("Tab 2", sections);
        let said = |menu: &crate::Menu| match menu.described() {
            Some(Described::Menu(m)) => m,
            other => panic!("{other:?}"),
        };
        let now = said(&menu);
        assert_eq!(now.options[0].heading.as_deref(), Some("Here"));
        assert_eq!(now.options[0].key, Some('o'));
        assert_eq!(now.options[1].key, None);
        assert_eq!((now.chosen, now.search), (0, None));
        press(&mut menu, "j");
        assert_eq!(said(&menu).chosen, 1);
        press(&mut menu, "/");
        press(&mut menu, "g");
        let found = said(&menu);
        assert_eq!(found.search.unwrap().text, "g");
        assert_eq!((found.options.len(), found.of), (1, 2));
        press(&mut menu, "Escape");
        assert_eq!(menu.act(Act::Go(1)), Step::Redraw);
        assert_eq!(said(&menu).chosen, 1);
        assert_eq!(menu.act(Act::Take(9)), Step::Same);
        assert_eq!(menu.act(Act::Take(1)), Step::Close(Outcome::Chose(1)));
    }

    #[test]
    fn closing_a_question_is_a_no() {
        let mut ask = crate::Confirm::new("Close it?").list(vec!["tab 2".into()]);
        press(&mut ask, "Tab");
        let Some(Described::Question(said)) = ask.described() else {
            panic!("no question")
        };
        assert_eq!((said.chosen, said.list.len()), (Answer::No, 1));
        assert_eq!(ask.act(Act::Close), Step::Close(Outcome::No));
        assert_eq!(ask.act(Act::Yes), Step::Close(Outcome::Yes));
    }

    #[test]
    fn a_long_list_is_described_around_its_chosen_row() {
        let items: Vec<PickItem> = (0..1000)
            .map(|i| PickItem::new(format!("éa row {i}"), i.to_string()))
            .collect();
        let mut list = crate::Picker::new("Rows", items).keep_order().exact();
        let said = |list: &crate::Picker| match list.described() {
            Some(Described::List(l)) => l,
            other => panic!("{other:?}"),
        };
        assert_eq!(said(&list).rows.len(), MOST_ROWS);
        assert_eq!(list.act(Act::Go(900)), Step::Redraw);
        let far = said(&list);
        assert_eq!((far.chosen, far.first, far.of), (900, 600, 1000));
        assert_eq!(far.rows[300].text, "éa row 900");
        for c in "row 7".chars() {
            list.key(Key::new(KeyCode::Char(c), Mods::NONE), &Look::default());
        }
        let found = said(&list);
        assert_eq!(found.typed.cursor, 5);
        assert_eq!(found.rows[0].matches[..3], [3, 4, 5]);
        assert!(matches!(
            list.act(Act::Take(0)),
            Step::Close(Outcome::Picked(p)) if p.value == "7"
        ));
    }
}
