//! The settings, as `Part::Settings` gives them.

use serde::{Deserialize, Serialize};

use crate::action::Choice;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub name: String,
    pub category: String,
    pub words: String,
    pub detail: String,
    pub kind: SettingKind,
    /// Those of `OneOf`, and those offered for `Words`.
    pub choices: Vec<Choice>,
    pub value: SettingValue,
    pub scope: SettingScope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    OnOff,
    OneOf,
    /// One of the choices, or words typed.
    Words,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    On(bool),
    Is(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingScope {
    /// Kept with your files, on every computer that has them.
    Everywhere,
    ThisComputer,
}
