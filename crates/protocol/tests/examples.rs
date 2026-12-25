//! Every message has examples in `examples/`, `frontend/<type>.json` and
//! `server/<type>.json`, each a list of messages, which are read and written
//! back unchanged. A frontend in another language is tested against the same
//! files, so they show every kind of thing a message can hold too.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use switchboard_protocol::action::{Answer, Asked, End, Go, Outcome, Target};
use switchboard_protocol::frontend::Wanted;
use switchboard_protocol::input::Input;
use switchboard_protocol::restart::RestartState;
use switchboard_protocol::server::{Change, Reply};
use switchboard_protocol::state::{Holds, Part, PromptPlace, Standing, ViewHolds, Who};
use switchboard_protocol::{FrontendMessage, ServerMessage, Speaks};

/// The names an enum's `type` can have, from the error serde gives for one it
/// doesn't.
fn types_of<T: DeserializeOwned>() -> BTreeSet<String> {
    let Err(refused) = serde_json::from_value::<T>(json!({ "type": "?" })) else {
        panic!("`?` is no type");
    };
    let refused = refused.to_string();
    let (_, expected) = refused.split_once("expected").expect("the types there are");
    let quoted = expected.split('`').skip(1).step_by(2);
    quoted.map(str::to_string).collect()
}

/// The examples of a side's messages, each read as `T` and written back.
fn examples_of<T: DeserializeOwned + Serialize>(side: &str) -> Vec<Value> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(side);
    let mut files = BTreeSet::new();
    let mut all = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let file = entry.unwrap().path();
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&file).unwrap();
        let examples: Vec<Value> = serde_json::from_str(&text).unwrap();
        assert!(!examples.is_empty(), "{side}/{name}.json has no example");
        for example in examples {
            assert_eq!(example["type"], name.as_str(), "in {side}/{name}.json");
            let read: T = serde_json::from_value(example.clone())
                .unwrap_or_else(|e| panic!("{side}/{name}.json: {e}: {example}"));
            assert_eq!(serde_json::to_value(read).unwrap(), example);
            all.push(example);
        }
        files.insert(name);
    }
    assert_eq!(files, types_of::<T>(), "the files of examples/{side}");
    all
}

/// Every object in `value` that is the kind of thing `T` is, by what `T`
/// reads, as its type.
fn types_in<T: DeserializeOwned>(value: &Value, found: &mut BTreeSet<String>) {
    if let Some(name) = value.get("type").and_then(Value::as_str)
        && serde_json::from_value::<T>(value.clone()).is_ok()
    {
        found.insert(name.to_string());
    }
    match value {
        Value::Object(fields) => fields.values().for_each(|v| types_in::<T>(v, found)),
        Value::Array(items) => items.iter().for_each(|v| types_in::<T>(v, found)),
        _ => {}
    }
}

#[test]
fn every_message_has_examples_read_and_written_back_unchanged() {
    let mut all = examples_of::<FrontendMessage>("frontend");
    all.extend(examples_of::<ServerMessage>("server"));
    let all = Value::Array(all);

    macro_rules! shown {
        ($($kind:ty),* $(,)?) => {$(
            let mut found = BTreeSet::new();
            types_in::<$kind>(&all, &mut found);
            assert_eq!(found, types_of::<$kind>(), "examples of {}", stringify!($kind));
        )*};
    }
    shown!(
        Answer,
        Asked,
        Change,
        End,
        Go,
        Holds,
        Input,
        Outcome,
        Part,
        PromptPlace,
        Reply,
        RestartState,
        Standing,
        Target,
        ViewHolds,
        Wanted,
        Who,
    );
}

#[test]
fn another_versions_hello_still_says_its_version() {
    let hello = json!({
        "type": "hello",
        "frontend": "a kind there isn't yet",
        "version": 4,
        "parts": [{ "type": "a part there isn't yet" }],
    });
    assert!(serde_json::from_value::<FrontendMessage>(hello.clone()).is_err());
    let speaks: Speaks = serde_json::from_value(hello).unwrap();
    assert_eq!(speaks.version, 4);
}
