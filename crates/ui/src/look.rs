//! The settings the boxes follow (`Look`), read as an overlay opens: taken
//! from src/ui/mod.rs when the drawing the apps share became a crate.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use crate::settings;
use crate::theme::{self, Theme};

/// The settings the boxes follow, read as an overlay opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Easy mode's × in a box's top edge (easy_keys), as render.js's
    /// `closable`.
    pub close: bool,
    pub theme: Theme,
    /// The empty columns beside a tab's narrow lone pane, where a box about
    /// the tab that goes in the middle is drawn as a pane instead when it
    /// fits there; set as the overlays are drawn
    /// for such a box alone (`Layer::about`), never under a view that
    /// covers the screen.
    pub middle: Option<Rect>,
}

impl Default for Look {
    /// The settings' defaults: easy mode off, dark.
    fn default() -> Look {
        Look {
            close: false,
            theme: Theme::DARK,
            middle: None,
        }
    }
}

impl Look {
    /// The look the settings give now. The theme is light when the theme
    /// setting says light, or says system on a terminal whose background is
    /// light (`theme`).
    /// The dark theme in the canvas's colors for a terminal that draws
    /// truecolor (`truecolor`), else as `read`.
    pub fn read_for(truecolor: bool) -> Look {
        let mut look = Look::read();
        if truecolor && look.theme == Theme::DARK {
            look.theme = Theme::DARK_TRUE;
        }
        look
    }

    pub fn read() -> Look {
        let all = settings::fresh(&["easy_keys", "theme"]);
        let light = all[1].as_ref().is_some_and(theme::light_for);
        Look {
            close: all[0] != Some(serde_json::Value::Bool(false)),
            theme: if light { Theme::LIGHT } else { Theme::DARK },
            middle: None,
        }
    }

    pub fn text(&self) -> Style {
        Style::new().fg(self.theme.text)
    }

    pub fn dim(&self) -> Style {
        Style::new().fg(self.theme.dim)
    }

    pub fn faint(&self) -> Style {
        Style::new().fg(self.theme.faint)
    }

    pub fn bright(&self) -> Style {
        Style::new().fg(self.theme.bright)
    }

    pub fn bold_bright(&self) -> Style {
        self.bright().add_modifier(Modifier::BOLD)
    }

    /// The yellow bold `›` beside the chosen option.
    pub fn pointer(&self) -> Span<'static> {
        Span::styled(
            "›",
            Style::new()
                .fg(crate::draw::YELLOW)
                .add_modifier(Modifier::BOLD),
        )
    }
}
