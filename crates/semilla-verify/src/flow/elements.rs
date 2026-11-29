//! The elements of a diff of two flow graphs (`elements`): each changed point and each arrow
//! that is not shared, for the lines of a fact and of `status --verbose`.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Anchor, Element, FlowGraph, FlowPoint, GraphDiff, Lines, Links, Part, arrow_line, changed_noun, point_anchor, point_element, point_word,
    short_path,
};
use crate::MirPlace;
use crate::flowalign::{Role, roles};

/// The elements of a diff: each changed point and each arrow that is not shared.
pub(super) fn elements(old: &FlowGraph, new: &FlowGraph, diff: &GraphDiff, lines: &mut Lines, symbol_links: &Links) -> Vec<Element> {
    let sides = DiffSides {
        graphs: [old, new],
        diff,
        roles: [roles(old), roles(new)],
        links: symbol_links,
    };
    let mut out = Vec::new();
    sides.single_points(lines, &mut out);
    sides.changed_points(lines, &mut out);
    sides.moved_points(lines, &mut out);
    sides.unshared_arrows(lines, &mut out);
    out
}

/// The two graphs of a diff (0: old, 1: new), the roles of their points, and the links of
/// their symbols.
struct DiffSides<'a> {
    graphs: [&'a FlowGraph; 2],
    diff: &'a GraphDiff,
    roles: [Vec<Role>; 2],
    links: &'a Links,
}

impl DiffSides<'_> {
    /// The side and the place of a point, if the point has a place.
    fn place(&self, side: usize, point: usize) -> Option<(usize, MirPlace)> {
        self.graphs[side].points[point].place().cloned().map(|at| (side, at))
    }

    /// The anchor of one point of one side.
    fn anchor(&self, side: usize, point: usize) -> Anchor {
        point_anchor(self.graphs[side], &self.roles[side], self.links, side, point)
    }

    /// The places of a pair of points: the old place first.
    fn pair_places(&self, a: usize, b: usize) -> Vec<(usize, MirPlace)> {
        [self.place(0, a), self.place(1, b)].into_iter().flatten().collect()
    }

    /// The anchor of a pair of points: the parts of the two anchors, the old part first. The pair
    /// is implicit only if the two points are implicit.
    fn pair_anchor(&self, a: usize, b: usize) -> Anchor {
        let mut anchor = self.anchor(0, a);
        let other = self.anchor(1, b);
        anchor.elements.extend(other.elements);
        anchor.points.extend(other.points);
        anchor.macro_tokens.extend(other.macro_tokens);
        anchor.implicit &= other.implicit;
        anchor
    }

    /// The elements of the added points, then of the removed points, each with its changed
    /// arrows that start at it.
    fn single_points(&self, lines: &mut Lines, out: &mut Vec<Element>) {
        let diff = self.diff;
        for (side, list, sign) in [(1usize, &diff.added, "+"), (0usize, &diff.removed, "−")] {
            let graph = self.graphs[side];
            let changed_arrows = if side == 1 { &diff.added_arrows } else { &diff.removed_arrows };
            for &point in list {
                let arrows: Vec<usize> = changed_arrows.iter().copied().filter(|index| graph.arrows[*index].0 == point).collect();
                let anchor = self.anchor(side, point);
                out.push(point_element(sign, graph, side, point, arrows, lines, anchor));
            }
        }
    }

    /// The elements of the pairs of points with a changed text.
    fn changed_points(&self, lines: &mut Lines, out: &mut Vec<Element>) {
        let [old, new] = self.graphs;
        for &(a, b) in &self.diff.changed {
            let (x, y) = (&old.points[a], &new.points[b]);
            let places = format!("({}, {})", lines.text(0, x), lines.text(1, y));
            let text = x.changed_line(y, &places, true);
            let detail = x.changed_line(y, &places, false);
            let places = self.pair_places(a, b);
            let anchor = self.pair_anchor(a, b);
            let words = if x.short_text() == y.short_text() {
                format!("`{}`", y.short_text())
            } else {
                format!("`{}` → `{}`", x.short_text(), y.short_text())
            };
            let parts = vec![Part {
                group: 2,
                label: format!("changed {}", changed_noun(&y.kind)),
                text: words,
            }];
            out.push(Element {
                places,
                details: vec![detail],
                text,
                arrows: Vec::new(),
                all: false,
                point: None,
                anchor,
                parts,
            });
        }
    }

    /// [R100.1-1] The elements of the points in a new order: `~ moved call `push`
    /// (src/lib.rs:-2, src/lib.rs:3)`.
    fn moved_points(&self, lines: &mut Lines, out: &mut Vec<Element>) {
        let [old, new] = self.graphs;
        for &(a, b) in &self.diff.moved {
            let (x, y) = (&old.points[a], &new.points[b]);
            let places = format!("({}, {})", lines.text(0, x), lines.text(1, y));
            let text = format!("~ moved {} `{}` {places}", y.kind, y.short_text());
            let detail = format!("~ moved {} `{}` {places}", y.kind, y.text);
            let at = self.pair_places(a, b);
            let anchor = self.pair_anchor(a, b);
            let parts = vec![Part {
                group: 2,
                label: format!("moved {}", point_word(new, b)),
                text: format!("`{}`", y.short_text()),
            }];
            out.push(Element {
                places: at,
                details: vec![detail],
                text,
                arrows: Vec::new(),
                all: false,
                point: None,
                anchor,
                parts,
            });
        }
    }

    /// [R98.2-1] The anchor point of an arrow that is not shared: an end with no pair (the first
    /// end first); else the new target of the same arrow on the other side (an arrow of the
    /// partner of its first point with the same label, to a point with no pair); else the point
    /// that selects the arrow (its first end), or its second end for an arrow of the entry.
    fn arrow_anchor(&self, side: usize, index: usize, paired: &[BTreeSet<usize>; 2], partner: &[BTreeMap<usize, usize>; 2]) -> (usize, usize) {
        let graphs = self.graphs;
        let (from, to, label) = &graphs[side].arrows[index];
        if !paired[side].contains(from) {
            return (side, *from);
        }
        if !paired[side].contains(to) {
            return (side, *to);
        }
        let other = 1 - side;
        let list = if other == 1 {
            &self.diff.added_arrows
        } else {
            &self.diff.removed_arrows
        };
        if let Some(start) = partner[side].get(from)
            && let Some(found) = list
                .iter()
                .map(|at| &graphs[other].arrows[*at])
                .find(|(a, b, name)| a == start && name == label && !paired[other].contains(b))
        {
            return (other, found.1);
        }
        if graphs[side].points[*from].kind == "entry" {
            (side, *to)
        } else {
            (side, *from)
        }
    }

    /// The elements of the added arrows, then of the removed arrows, that no point element
    /// shows.
    fn unshared_arrows(&self, lines: &mut Lines, out: &mut Vec<Element>) {
        let diff = self.diff;
        let shown: BTreeSet<(usize, usize)> = out.iter().flat_map(|element| element.arrows.iter().copied()).collect();
        let paired: [BTreeSet<usize>; 2] = [diff.pairs.iter().map(|(a, _)| *a).collect(), diff.pairs.iter().map(|(_, b)| *b).collect()];
        let partner: [BTreeMap<usize, usize>; 2] = [diff.pairs.iter().copied().collect(), diff.pairs.iter().map(|(a, b)| (*b, *a)).collect()];
        for (side, list, sign) in [(1usize, &diff.added_arrows, "+"), (0usize, &diff.removed_arrows, "−")] {
            let graph = self.graphs[side];
            for &index in list {
                if shown.contains(&(side, index)) {
                    continue;
                }
                let (from, to, _) = &graph.arrows[index];
                let text = arrow_line(sign, graph, side, index, lines, true);
                let detail = arrow_line(sign, graph, side, index, lines, false);
                // An arrow with an end that has no pair goes with that end. An arrow between two
                // points that pair goes with a fact that holds the two ends: the edit between them.
                let single = if side == 1 { &diff.added } else { &diff.removed };
                let ends: Vec<usize> = [*from, *to].into_iter().filter(|end| single.contains(end)).collect();
                let all = ends.is_empty();
                let (anchor_side, anchor_point) = self.arrow_anchor(side, index, &paired, &partner);
                let anchor = self.anchor(anchor_side, anchor_point);
                let ends = if all { vec![*from, *to] } else { ends };
                let places = ends.into_iter().filter_map(|end| self.place(side, end)).collect();
                let parts = vec![Part {
                    group: if side == 1 { 3 } else { 4 },
                    label: "arrow".into(),
                    text: String::new(),
                }];
                out.push(Element {
                    places,
                    details: vec![detail],
                    text,
                    arrows: vec![(side, index)],
                    all,
                    point: None,
                    anchor,
                    parts,
                });
            }
        }
    }
}

impl FlowPoint {
    /// The line of a changed point (`self` is the old point, `to` the new point). `short`: the
    /// line of a fact. It shows the short forms only if they differ, else the full texts. The
    /// callees of a construct or of the panic of a macro that only one side has: in a fact line
    /// only if the texts are equal, in `status --verbose` always.
    fn changed_line(&self, to: &FlowPoint, places: &str, short: bool) -> String {
        let (x, y) = (self, to);
        let mark = |point: &FlowPoint| point.mark.as_ref().map_or_default(|mark| format!(" [{mark}]"));
        let (from, to) = if short && x.short_text() != y.short_text() {
            (x.short_text(), y.short_text())
        } else {
            (x.text.clone(), y.text.clone())
        };
        let form = |text: &String| if short { short_path(text) } else { text.clone() };
        let gone = x
            .calls
            .iter()
            .filter(|text| !y.calls.contains(text))
            .map(|text| format!("−`{}`", form(text)));
        let added = y
            .calls
            .iter()
            .filter(|text| !x.calls.contains(text))
            .map(|text| format!("+`{}`", form(text)));
        let callees = gone.chain(added).collect::<Vec<_>>().join(" ");
        let same = x.text == y.text && x.mark == y.mark;
        match (same, callees.is_empty()) {
            (true, _) => format!("~ {} `{from}`{} {places}: callees {callees}", y.kind, mark(y)),
            (false, false) if !short => format!("~ {} `{from}`{} → `{to}`{} {places}; callees {callees}", y.kind, mark(x), mark(y)),
            _ => format!("~ {} `{from}`{} → `{to}`{} {places}", y.kind, mark(x), mark(y)),
        }
    }
}
