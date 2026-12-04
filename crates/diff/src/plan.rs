//! The plan as one figure in cells: a box a chapter in reading order, the
//! person using it at the left, each arrow pointing from the chapter that
//! hands something on to the one taking it, with the example's value (or a
//! few words) on it. It is at most one row plus one under it: the top row
//! runs from the chapter feeding the person down its first-listed
//! feeders, and a top box's other feeders go in the row under it,
//! starting under the next column, each with an arrow up. A change whose
//! plan doesn't fit that (a box under the top row with a feeder of its
//! own, a chapter on no arrow) has no figure, and its chapters are listed
//! numbered instead, as one with no flow is.
//!
//! Under each chapter's title the Story view draws a strip, the chapters
//! told in reading order with that one lit (`strip`).

use super::story::{Kind, Story};

/// A box of the figure's top row: its chapter (0 for the person), and
/// what the arrow into it from the box to its right says ("" for the last).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Top {
    pub chapter: usize,
    pub says: String,
}

/// A box of the row under: its chapter, the top row's column it starts
/// under, the column whose box it feeds (always one to its left), and what
/// its arrow says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Under {
    pub chapter: usize,
    pub column: usize,
    pub into: usize,
    pub says: String,
}

/// The figure: its top row, the person first, and the row under it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Figure {
    pub top: Vec<Top>,
    pub under: Vec<Under>,
}

/// The story's plan laid out as one row and one under it; `None` with no
/// flow, or a plan that doesn't fit, whose chapters are listed numbered.
pub fn figure(story: &Story) -> Option<Figure> {
    let told = story.told();
    if !story.flow || told == 0 {
        return None;
    }
    let feeders = |n: usize| story.edges.iter().filter(move |e| e.to == n);
    let mut placed = vec![false; told + 1];
    placed[0] = true;
    let mut top = vec![Top {
        chapter: 0,
        says: String::new(),
    }];
    // The top row: each box's first-listed feeder, from the person on.
    let mut at = 0;
    while let Some(edge) = feeders(at).find(|e| e.from <= told && !placed[e.from]) {
        top.last_mut().expect("the person").says = edge.says.clone();
        placed[edge.from] = true;
        top.push(Top {
            chapter: edge.from,
            says: String::new(),
        });
        at = edge.from;
    }
    // The row under: each top box's other feeders.
    let mut under: Vec<Under> = Vec::new();
    for (column, t) in top.iter().enumerate() {
        for edge in feeders(t.chapter) {
            if edge.from > told || placed[edge.from] {
                continue;
            }
            placed[edge.from] = true;
            let start = under.last().map_or(0, |u| u.column + 1).max(column + 1);
            under.push(Under {
                chapter: edge.from,
                column: start,
                into: column,
                says: edge.says.clone(),
            });
        }
    }
    let fed_under = under.iter().any(|u| feeders(u.chapter).next().is_some());
    let all_placed = placed.iter().all(|p| *p);
    (all_placed && !fed_under && top.len() > 1).then_some(Figure { top, under })
}

/// A chip of the strip: its chapter, whether it is lit, and what stands
/// before it: "◀" when it feeds the chip before it, else "·" ("" for the
/// first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub chapter: usize,
    pub lit: bool,
    pub before: &'static str,
}

/// The strip under chapter `lit`'s title: the chapters told, in reading
/// order, that one lit (none for Also changed and Tests).
pub fn strip(story: &Story, lit: usize) -> Vec<Chip> {
    let lit = story
        .chapter(lit)
        .filter(|c| c.kind == Kind::Told)
        .map_or(0, |_| lit);
    (1..=story.told())
        .map(|n| Chip {
            chapter: n,
            lit: n == lit,
            before: match n {
                1 => "",
                _ if story.edges.iter().any(|e| e.from == n && e.to == n - 1) => "◀",
                _ => "·",
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::story::{ALSO, Chapter, Edge};

    fn story(chapters: usize, edges: &[(usize, usize)]) -> Story {
        Story {
            chapters: (1..=chapters)
                .map(|n| Chapter {
                    title: format!("C{n}"),
                    ..Default::default()
                })
                .chain([Chapter {
                    title: ALSO.into(),
                    kind: Kind::Also,
                    ..Default::default()
                }])
                .collect(),
            flow: !edges.is_empty(),
            edges: edges
                .iter()
                .map(|&(from, to)| Edge {
                    from,
                    to,
                    says: format!("{from}>{to}"),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn tops(f: &Figure) -> Vec<(usize, &str)> {
        f.top.iter().map(|t| (t.chapter, t.says.as_str())).collect()
    }

    #[test]
    fn a_chain_is_one_row() {
        let f = figure(&story(3, &[(1, 0), (2, 1), (3, 2)])).unwrap();
        assert_eq!(tops(&f), [(0, "1>0"), (1, "2>1"), (2, "3>2"), (3, "")]);
        assert!(f.under.is_empty());
    }

    #[test]
    fn a_second_feeder_goes_under_the_next_column() {
        // As board 204: 1 feeds you, 2 feeds 1, 4 and 3 both feed 2.
        let f = figure(&story(4, &[(1, 0), (2, 1), (4, 2), (3, 2)])).unwrap();
        assert_eq!(tops(&f), [(0, "1>0"), (1, "2>1"), (2, "4>2"), (4, "")]);
        assert_eq!(
            f.under,
            [Under {
                chapter: 3,
                column: 3,
                into: 2,
                says: "3>2".into()
            }]
        );
    }

    #[test]
    fn no_flow_or_one_that_does_not_fit_lists_the_chapters() {
        assert_eq!(figure(&story(3, &[])), None, "no flow");
        assert_eq!(
            figure(&story(3, &[(1, 0), (2, 1)])),
            None,
            "a chapter on no arrow"
        );
        assert_eq!(
            figure(&story(4, &[(1, 0), (2, 0), (3, 2), (4, 1)])),
            None,
            "a box under the top row with a feeder of its own"
        );
    }

    #[test]
    fn the_strip_lights_its_chapter_and_none_for_also_changed() {
        let s = story(3, &[(1, 0), (2, 1), (3, 1)]);
        let chips = strip(&s, 2);
        let seen: Vec<(usize, bool, &str)> =
            chips.iter().map(|c| (c.chapter, c.lit, c.before)).collect();
        assert_eq!(seen, [(1, false, ""), (2, true, "◀"), (3, false, "·")]);
        assert!(strip(&s, 4).iter().all(|c| !c.lit), "Also changed");
    }
}
