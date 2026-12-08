//! A map as a Mermaid flowchart, which the view draws as a picture through
//! the PR view's renderer where the terminal takes pictures, and as
//! characters elsewhere (`views::mermaid`, which reads the shapes and
//! passes over the classes). Each status has a shape of its own, a color
//! of its own in the picture and its mark before the label, so the
//! characters still tell them apart; the current behavior has a thick
//! yellow edge and a ▶ before its label, and what changed at the event
//! shown a blue edge.

use std::collections::HashSet;

use super::history::{Map, Status};

/// A status's shape, opened and closed around the label.
fn shape(status: Status) -> (&'static str, &'static str) {
    match status {
        Status::Untested => ("[", "]"),
        Status::Red => ("(", ")"),
        Status::Green => ("([", "])"),
        Status::Question => ("{", "}"),
        Status::Discovery => ("{{", "}}"),
        Status::Deferred => ("[/", "/]"),
        Status::Discarded => ("[\\", "\\]"),
    }
}

/// The mark a status's label starts with, which the view's legend and list
/// give it too.
pub fn mark(status: Status) -> &'static str {
    match status {
        Status::Untested => "□",
        Status::Red => "●",
        Status::Green => "◉",
        Status::Question => "◆",
        Status::Discovery => "⬡",
        Status::Deferred => "▱",
        Status::Discarded => "×",
    }
}

/// A status's class, fill, stroke and text colors.
fn class(status: Status) -> &'static str {
    match status {
        Status::Untested => "fill:#4b5563,stroke:#9ca3af,color:#f9fafb",
        Status::Red => "fill:#b91c1c,stroke:#fca5a5,color:#fef2f2",
        Status::Green => "fill:#15803d,stroke:#86efac,color:#f0fdf4",
        Status::Question => "fill:#b45309,stroke:#fcd34d,color:#fffbeb",
        Status::Discovery => "fill:#6d28d9,stroke:#c4b5fd,color:#f5f3ff",
        Status::Deferred => "fill:#334155,stroke:#94a3b8,color:#cbd5e1,stroke-dasharray:4 3",
        Status::Discarded => "fill:#1f2937,stroke:#6b7280,color:#9ca3af,stroke-dasharray:2 3",
    }
}

fn class_name(status: Status) -> String {
    format!("s_{}", format!("{status:?}").to_lowercase())
}

/// Text Mermaid reads as a label, whatever it holds.
fn label(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('"', "#quot;")
        .replace('|', "#124;")
        .replace('%', "#37;")
}

/// The map's flowchart, the behaviors in `changed` lit.
pub fn source(map: &Map, changed: &HashSet<String>) -> String {
    let mut out = String::from("flowchart TD\n");
    // Each behavior is `n<k>` to Mermaid and each group `g<k>`, ids both
    // renderers read whatever the map's own are (`B1-`), which the labels
    // carry.
    let at = |id: &str| {
        map.nodes
            .iter()
            .position(|n| n.id == id)
            .map_or_else(|| "n_".to_string(), |k| format!("n{k}"))
    };
    let node = |n: &super::history::Node| {
        let (open, close) = shape(n.status);
        let current = if map.current.as_deref() == Some(n.id.as_str()) {
            "▶ "
        } else {
            ""
        };
        format!(
            "{}{open}\"{current}{} {} · {}\"{close}",
            at(&n.id),
            mark(n.status),
            n.id,
            label(&n.label)
        )
    };
    for (k, g) in map.groups.iter().enumerate() {
        out.push_str(&format!("  subgraph g{k}[\"{}\"]\n", label(&g.label)));
        for n in map
            .nodes
            .iter()
            .filter(|n| n.group.as_deref() == Some(&g.id))
        {
            out.push_str(&format!("    {}\n", node(n)));
        }
        out.push_str("  end\n");
    }
    for n in map.nodes.iter().filter(|n| n.group.is_none()) {
        out.push_str(&format!("  {}\n", node(n)));
    }
    for e in &map.edges {
        if e.label.trim().is_empty() {
            out.push_str(&format!("  {} --> {}\n", at(&e.from), at(&e.to)));
        } else {
            out.push_str(&format!(
                "  {} -->|\"{}\"| {}\n",
                at(&e.from),
                label(&e.label),
                at(&e.to)
            ));
        }
    }
    for status in Status::ALL {
        let ids: Vec<String> = map
            .nodes
            .iter()
            .filter(|n| n.status == status)
            .map(|n| at(&n.id))
            .collect();
        if ids.is_empty() {
            continue;
        }
        let name = class_name(status);
        out.push_str(&format!("  classDef {name} {}\n", class(status)));
        out.push_str(&format!("  class {} {name}\n", ids.join(",")));
    }
    let mut lit: Vec<String> = map
        .nodes
        .iter()
        .filter(|n| changed.contains(&n.id))
        .map(|n| at(&n.id))
        .collect();
    lit.sort();
    if !lit.is_empty() {
        out.push_str("  classDef changed stroke:#38bdf8,stroke-width:3px\n");
        out.push_str(&format!("  class {} changed\n", lit.join(",")));
    }
    if let Some(current) = map.current.as_deref().filter(|c| map.node(c).is_some()) {
        out.push_str("  classDef current stroke:#facc15,stroke-width:5px\n");
        out.push_str(&format!("  class {} current\n", at(current)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior_map::history::{self, tests::event};

    #[test]
    fn each_status_has_its_shape_and_the_current_one_is_lit() {
        let e = history::parse(&event(
            "discovery",
            &[("B1", "green"), ("B2", "question"), ("B3", "discovery")],
            Some("B2"),
        ))
        .unwrap();
        let changed: HashSet<String> = ["B3".to_string()].into();
        let src = source(&e.map, &changed);
        assert!(src.contains("n0([\"◉ B1 · Behavior B1\"])"), "{src}");
        assert!(src.contains("n1{\"▶ ◆ B2 · Behavior B2\"}"), "{src}");
        assert!(src.contains("n2{{\"⬡ B3 · Behavior B3\"}}"), "{src}");
        assert!(src.contains("class n1 current"), "{src}");
        assert!(src.contains("class n2 changed"), "{src}");
        // Drawn as characters where pictures aren't.
        let drawn = crate::views::mermaid::draw(&src, 120).expect("a flowchart");
        // with each status's mark and the current one's ▶.
        assert!(drawn.contains("⬡ B3 · Behavior B3"), "{drawn}");
        assert!(drawn.contains("▶ ◆ B2"), "{drawn}");
    }

    #[test]
    fn a_pipe_in_an_edge_label_keeps_the_edge_s_ends() {
        let mut e = history::parse(&event("added", &[("B1", "red"), ("B2", "red")], None)).unwrap();
        e.map.edges.push(history::Edge {
            from: "B1".into(),
            to: "B2".into(),
            label: "read | write 100%%".into(),
        });
        let src = source(&e.map, &HashSet::new());
        assert!(
            src.contains("n0 -->|\"read #124; write 100#37;#37;\"| n1"),
            "{src}"
        );
        let drawn = crate::views::mermaid::draw(&src, 120).expect("a flowchart");
        assert!(drawn.contains("read | write 100%%"), "{drawn}");
    }

    #[test]
    fn an_id_ending_in_a_dash_keeps_its_label_and_edges() {
        let e = history::parse(&event("added", &[("B1-", "red"), ("B2", "green")], None)).unwrap();
        let mut map = e.map;
        map.edges.push(history::Edge {
            from: "B1-".into(),
            to: "B2".into(),
            label: String::new(),
        });
        let drawn =
            crate::views::mermaid::draw(&source(&map, &HashSet::new()), 120).expect("a flowchart");
        assert!(drawn.contains("● B1- · Behavior B1-"), "{drawn}");
    }

    #[test]
    fn groups_hold_their_behaviors_and_quotes_are_kept_out() {
        let mut e = history::parse(&event("added", &[("B1", "untested")], None)).unwrap();
        e.map.groups.push(history::Group {
            id: "G1".into(),
            label: "When \"empty\"".into(),
        });
        e.map.nodes[0].group = Some("G1".into());
        let src = source(&e.map, &HashSet::new());
        assert!(
            src.contains("subgraph g0[\"When #quot;empty#quot;\"]\n    n0["),
            "{src}"
        );
    }
}
