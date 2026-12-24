//! For the unit tests that hold the core protocol (crates/protocol) to what
//! the macOS app is sent and asks for today: each thing has a
//! place in it, or a line saying what replaces it. What there is today is
//! read from the source, so a field or a message added fails until it is
//! given one, and a place named must be there in the protocol's own source.

use std::collections::BTreeSet;
use std::path::Path;

pub enum Covered {
    /// A type's field or an enum's variant (`Tab.branch`, `Wanted.History`).
    At(&'static str),
    /// An action, by its name (`switchboard_protocol::action::names`).
    Action(&'static str),
    /// Nowhere: what replaces it.
    Instead(&'static str),
}

/// Fails unless `table` covers `today` exactly, each place being there.
pub fn check(today: &BTreeSet<String>, table: &[(&str, Covered)]) {
    let covered: BTreeSet<String> = table.iter().map(|(what, _)| what.to_string()).collect();
    assert_eq!(covered.len(), table.len(), "something is covered twice");
    let missing: Vec<&String> = today.difference(&covered).collect();
    assert!(
        missing.is_empty(),
        "give each a place in crates/protocol, or a line saying what replaces it: {missing:#?}"
    );
    let gone: Vec<&String> = covered.difference(today).collect();
    assert!(gone.is_empty(), "no longer there: {gone:#?}");
    let (places, actions) = protocol();
    for (what, covered) in table {
        match covered {
            Covered::At(place) => assert!(places.contains(*place), "{what}: no {place}"),
            Covered::Action(name) => assert!(actions.contains(*name), "{what}: no action {name}"),
            Covered::Instead(why) => assert!(!why.is_empty(), "{what}: say what replaces it"),
        }
    }
}

fn parsed(file: &str) -> syn::File {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    let source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{file}: {e}"));
    syn::parse_file(&source).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// Every place in the protocol, and the names of its actions.
fn protocol() -> (BTreeSet<String>, BTreeSet<String>) {
    let mut places = BTreeSet::new();
    let mut actions = BTreeSet::new();
    for file in [
        "action", "frontend", "grid", "input", "server", "state", "whole",
    ] {
        for item in parsed(&format!("crates/protocol/src/{file}.rs")).items {
            match item {
                syn::Item::Struct(s) => {
                    let fields = s.fields.iter().filter_map(|f| f.ident.as_ref());
                    places.extend(fields.map(|f| format!("{}.{f}", s.ident)));
                }
                syn::Item::Enum(e) => {
                    for variant in &e.variants {
                        let name = format!("{}.{}", e.ident, variant.ident);
                        let fields = variant.fields.iter().filter_map(|f| f.ident.as_ref());
                        places.extend(fields.map(|f| format!("{name}.{f}")));
                        places.insert(name);
                    }
                }
                syn::Item::Mod(names) if names.ident == "names" => {
                    for item in names.content.into_iter().flat_map(|(_, items)| items) {
                        if let syn::Item::Const(c) = item
                            && let syn::Expr::Lit(value) = &*c.expr
                            && let syn::Lit::Str(name) = &value.lit
                        {
                            actions.insert(name.value());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    (places, actions)
}

/// The fields of a struct, the variants of an enum or the methods of a
/// trait, as `<name>.<member>`.
pub fn members(file: &str, name: &str) -> BTreeSet<String> {
    let members: Vec<String> = parsed(file)
        .items
        .into_iter()
        .find_map(|item| match item {
            syn::Item::Struct(s) if s.ident == name => Some(
                s.fields
                    .iter()
                    .filter_map(|f| Some(f.ident.as_ref()?.to_string()))
                    .collect(),
            ),
            syn::Item::Enum(e) if e.ident == name => {
                Some(e.variants.iter().map(|v| v.ident.to_string()).collect())
            }
            syn::Item::Trait(t) if t.ident == name => Some(
                t.items
                    .iter()
                    .filter_map(|i| match i {
                        syn::TraitItem::Fn(f) => Some(f.sig.ident.to_string()),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {name} in {file}"));
    members.iter().map(|m| format!("{name}.{m}")).collect()
}
