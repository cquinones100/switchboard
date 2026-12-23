//! For the unit tests that hold the core protocol (crates/protocol) to what
//! the phone and the macOS app are sent and ask for today: each thing has a
//! place in it, or a line saying what replaces it. What there is today is
//! read from the source, so a field or a message added fails until it is
//! given one, and a place named must be there in the protocol's own source.

use std::collections::BTreeSet;
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::{self, Visit};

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
    for file in ["action", "frontend", "grid", "input", "server", "state"] {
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

/// The keys of the JSON a file's functions write, tests left out: those of
/// each `json!`, and those set by name (`view["again"] = ...`,
/// `fields.insert("build".into(), ...)`). Each is `<function>.<key>`, with
/// the `let` it is written for and the keys it is under between them
/// (`snapshot.tab.turn.at`).
pub fn json_keys(file: &str) -> BTreeSet<String> {
    let mut keys = JsonKeys::default();
    keys.visit_file(&parsed(file));
    keys.found
}

#[derive(Default)]
struct JsonKeys {
    /// The function, and the `let` in it, the JSON is written in.
    within: String,
    found: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for JsonKeys {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if module.ident != "tests" {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        self.within = function.sig.ident.to_string();
        visit::visit_item_fn(self, function);
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        self.within = function.sig.ident.to_string();
        visit::visit_impl_item_fn(self, function);
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        let outside = self.within.clone();
        let pattern = match &local.pat {
            syn::Pat::Type(typed) => &*typed.pat,
            pattern => pattern,
        };
        if let syn::Pat::Ident(name) = pattern {
            self.within = format!("{outside}.{}", name.ident);
        }
        visit::visit_local(self, local);
        self.within = outside;
    }

    fn visit_macro(&mut self, called: &'ast syn::Macro) {
        if called
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "json")
        {
            let within = self.within.clone();
            self.value(called.tokens.clone(), &within);
        }
    }

    fn visit_expr_assign(&mut self, set: &'ast syn::ExprAssign) {
        if let syn::Expr::Index(at) = &*set.left
            && let syn::Expr::Lit(key) = &*at.index
            && let syn::Lit::Str(key) = &key.lit
        {
            self.found
                .insert(format!("{}.{}", self.within, key.value()));
        }
        visit::visit_expr_assign(self, set);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let mut args = call.args.iter();
        if call.method == "insert"
            && let (Some(syn::Expr::MethodCall(key)), Some(_)) = (args.next(), args.next())
            && let syn::Expr::Lit(key) = &*key.receiver
            && let syn::Lit::Str(key) = &key.lit
        {
            self.found
                .insert(format!("{}.{}", self.within, key.value()));
        }
        visit::visit_expr_method_call(self, call);
    }
}

impl JsonKeys {
    /// A value in a `json!`: an object, a list, or Rust with others in it.
    fn value(&mut self, tokens: TokenStream, under: &str) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        if let [TokenTree::Group(group)] = &tokens[..] {
            match group.delimiter() {
                Delimiter::Brace => return self.object(group.stream(), under),
                Delimiter::Bracket => {
                    for item in split_at_commas(group.stream()) {
                        self.value(item.into_iter().collect(), under);
                    }
                    return;
                }
                _ => {}
            }
        }
        self.rust(tokens.into_iter().collect(), under);
    }

    /// Rust within a value, for the `json!`s in it.
    fn rust(&mut self, tokens: TokenStream, under: &str) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        for (at, token) in tokens.iter().enumerate() {
            let TokenTree::Group(group) = token else {
                continue;
            };
            let is_json = at >= 2
                && matches!(&tokens[at - 1], TokenTree::Punct(p) if p.as_char() == '!')
                && matches!(&tokens[at - 2], TokenTree::Ident(i) if i == "json");
            if is_json {
                self.value(group.stream(), under);
            } else {
                self.rust(group.stream(), under);
            }
        }
    }

    fn object(&mut self, tokens: TokenStream, under: &str) {
        for entry in split_at_commas(tokens) {
            if let [TokenTree::Literal(key), TokenTree::Punct(colon), value @ ..] = &entry[..]
                && colon.as_char() == ':'
                && let Ok(key) = syn::parse_str::<syn::LitStr>(&key.to_string())
            {
                let path = format!("{under}.{}", key.value());
                self.value(value.iter().cloned().collect(), &path);
                self.found.insert(path);
            }
        }
    }
}

fn split_at_commas(tokens: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut parts = vec![Vec::new()];
    for token in tokens {
        match &token {
            TokenTree::Punct(p) if p.as_char() == ',' => parts.push(Vec::new()),
            _ => parts.last_mut().expect("one at least").push(token),
        }
    }
    parts
}
