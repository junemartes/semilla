//! [R90.1-1] The element diff of a body pair: the alignment, the map of the locals, the pairs
//! that fit, and the output with the sources and the table.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Bijection, Element, ElementDiff, Group, Number, OrderKey, Pairs, Parsed, Place, RecordElements, Rest, Side, Symbol, Table, align_weighted,
    bounds, branch, dependence, element_kind, fingerprints, fold_copies, key, near, parse, place_of, record_symbol, region_pairs, source_order,
    unique,
};

/// The ranges of the elements of a side: the tokens and the macro call.
type Ranges = [(Option<Place>, Option<Place>)];

/// The key of each element: the text without its numbers, and the numbers.
type Keys = Vec<(String, Vec<Number>)>;

/// The block targets of each pair (old block, new block).
type Targets = Vec<Vec<(usize, usize)>>;

/// [`diff_inner`](super::diff_inner) with the test `jump` of a jump element.
pub(super) fn diff_body(
    old: (&str, &RecordElements),
    new: (&str, &RecordElements),
    order: [Option<&[OrderKey]>; 2],
    explained: [&BTreeSet<Place>; 2],
    jump: impl Fn(&str) -> bool,
) -> Option<ElementDiff> {
    let no_symbols = old.1.v == 0 || new.1.v == 0;
    let (old_record, new_record) = (old.1, new.1);
    let texts = [old.0, new.0];
    let symbols = [old.1.symbols().unwrap_or_default(), new.1.symbols().unwrap_or_default()];
    let holds = [old.1.holds(), new.1.holds()];
    let sides = [old, new].map(|(text, elements)| (parse(text), elements.ranges()));
    for (parsed, ranges) in &sides {
        if ranges.as_ref().is_none_or(|ranges| ranges.len() != parsed.elements.len()) {
            return None;
        }
    }
    let [(old, old_ranges), (new, new_ranges)] = sides;
    let (old_ranges, new_ranges) = (old_ranges?, new_ranges?);
    let aligned = Aligned::of([&old, &new], [&old_ranges, &new_ranges], order)?;
    let partner = &aligned.partner;
    let (same, same_new) = same_flags(partner, new.elements.len(), [&aligned.folded[0], &aligned.folded[1]]);
    // Design 45: the changed locals and cleanup blocks that explain each element that differs.
    let side = |parsed, keys, same, blocks, ranges, heads, record| Side {
        parsed,
        keys,
        same,
        blocks,
        ranges,
        heads,
        record,
    };
    let data = [
        side(
            &old,
            &aligned.keys[0],
            &same,
            &aligned.blocks[0],
            &old_ranges,
            &aligned.heads[0],
            old_record,
        ),
        side(
            &new,
            &aligned.keys[1],
            &same_new,
            &aligned.blocks[1],
            &new_ranges,
            &aligned.heads[1],
            new_record,
        ),
    ];
    let sources = dependence(&data, &aligned.locals, partner, &aligned.pairs);
    let (changed_pairs, moved_pairs) = regions(&data, &aligned, &symbols, explained);
    let changed: Vec<(Place, Place)> = changed_pairs
        .iter()
        .copied()
        .filter_map(|(a, b)| {
            Some((
                old_ranges[near(&aligned.blocks[0], &old_ranges, a)].0.clone()?,
                new_ranges[near(&aligned.blocks[1], &new_ranges, b)].0.clone()?,
            ))
        })
        .collect();
    let mut out = ElementDiff {
        changed,
        old: differing(&data[0], (&symbols[0], holds[0].as_deref()), &sources[0], &jump),
        new: differing(&data[1], (&symbols[1], holds[1].as_deref()), &sources[1], &jump),
        other: old.other != new.other || old.args != new.args,
        no_symbols,
        evaluated: old_record.c || new_record.c,
        own: [&old_record, &new_record]
            .iter()
            .enumerate()
            .filter_map(|(side, record)| Some((side, record_symbol(&record.f, record.s.get(record.o? as usize)?)?)))
            .collect(),
        pairs: partner
            .iter()
            .enumerate()
            .filter_map(|(a, b)| Some((old_ranges[a].0.clone()?, new_ranges[(*b)?].0.clone()?)))
            .collect(),
        transforms: Vec::new(),
        reorder: None,
        positions: None,
        table: None,
        graph_tables: Vec::new(),
    };
    // [R97.2-1] The table of the body pair, for the plain diff (not for the diff of a check of
    // design 94, whose sides have keys).
    if order.iter().all(Option::is_none) {
        out.table = Some(std::sync::Arc::new(body_table(&data, texts, &aligned, &changed_pairs, &moved_pairs)));
        out.graph_tables = out.table.iter().cloned().collect();
    }
    unique(&mut out.old);
    unique(&mut out.new);
    out.pairs.sort();
    out.pairs.dedup();
    out.changed.sort();
    out.changed.dedup();
    Some(out)
}

/// The alignment of the elements of the two sides (old 0, new 1), the map of the locals, and
/// the equal partner of each old element.
struct Aligned {
    keys: [Keys; 2],
    /// The use that each folded copy folds into.
    folded: [Vec<Option<usize>>; 2],
    /// The block of each element.
    blocks: [Vec<usize>; 2],
    /// The order of the alignment (the indices of the elements).
    order: [Vec<usize>; 2],
    /// The first element of each block.
    heads: [BTreeMap<usize, usize>; 2],
    locals: Bijection,
    /// The pairs of the second alignment.
    pairs: Vec<(usize, usize)>,
    /// The equal partner of each old element.
    partner: Vec<Option<usize>>,
}

impl Aligned {
    /// Steps 1 to 4 and the two passes of the pairs that fit. `None`: a list of keys that does
    /// not fit the elements.
    fn of(parsed: [&Parsed; 2], ranges: [&Ranges; 2], order: [Option<&[OrderKey]>; 2]) -> Option<Self> {
        let [old, new] = parsed;
        let (mut old_keys, mut new_keys) = (keys(old), keys(new));
        let args = old.args.min(new.args);
        // Step 1: a copy into a temporary that the next element uses one time folds into that
        // element.
        let old_folded = fold_copies(old, &mut old_keys, args);
        let new_folded = fold_copies(new, &mut new_keys, args);
        // Step 2: the order of the source, and the weighted alignment.
        let (old_blocks, new_blocks) = (block_of(old), block_of(new));
        let old_order = side_order(order[0], &old_blocks, ranges[0], &old_folded)?;
        let new_order = side_order(order[1], &new_blocks, ranges[1], &new_folded)?;
        let anchors = Anchors::new(order.iter().all(Option::is_none), [&old_blocks, &new_blocks], ranges);
        let orders = [old_order.as_slice(), new_order.as_slice()];
        let pairs = anchors.align(&ordered(&old_order, &old_keys), &ordered(&new_order, &new_keys), orders);
        // Step 3: the map of the locals by votes. Each pair votes for the pairs of its locals; the
        // pairs with the most votes win, one-to-one, with equal types.
        let mut locals = Bijection::default();
        for local in 0..=args {
            locals.add(local, local);
        }
        let keys = [old_keys.as_slice(), new_keys.as_slice()];
        vote(&pairs, keys, [old, new], &mut locals);
        // Step 4: a second alignment with the locals of the map: two elements with equal keys and
        // locals that do not agree with the map do not pair. A local with no partner is `?` on the
        // two sides. Then the new pairs vote for the locals with no partner.
        let old_concrete = concrete(&old_order, &old_keys, |local| locals.forward.get(&local).copied());
        let new_concrete = concrete(&new_order, &new_keys, |local| locals.back.contains_key(&local).then_some(local));
        let pairs = anchors.align(&old_concrete, &new_concrete, orders);
        vote(&pairs, keys, [old, new], &mut locals);
        let (mut partner, targets) = fit_pairs(&pairs, keys, &locals, old.elements.len());
        let heads = [block_heads(old), block_heads(new)];
        drop_broken_targets(&mut partner, &targets, &heads);
        Some(Self {
            keys: [old_keys, new_keys],
            folded: [old_folded, new_folded],
            blocks: [old_blocks, new_blocks],
            order: [old_order, new_order],
            heads,
            locals,
            pairs,
            partner,
        })
    }
}

fn keys(parsed: &Parsed) -> Keys {
    parsed.elements.iter().map(|(text, _)| key(text)).collect()
}

fn block_of(parsed: &Parsed) -> Vec<usize> {
    parsed.elements.iter().map(|(_, block)| *block).collect()
}

/// The order of the alignment of a side: by the order keys of the check when it gives them,
/// else the order of the source. `None`: the count of the keys is not the count of the elements.
fn side_order(keys: Option<&[OrderKey]>, blocks: &[usize], ranges: &Ranges, folded: &[Option<usize>]) -> Option<Vec<usize>> {
    let Some(keys) = keys else {
        return Some(source_order(blocks, ranges, folded));
    };
    if keys.len() != folded.len() {
        return None;
    }
    let mut list: Vec<(&OrderKey, usize)> = (0..keys.len())
        .filter(|index| folded[*index].is_none())
        .map(|index| (&keys[index], index))
        .collect();
    list.sort();
    Some(list.into_iter().map(|(_, index)| index).collect())
}

/// The keys of the elements in an order.
fn ordered(order: &[usize], keys: &[(String, Vec<Number>)]) -> Vec<String> {
    order.iter().map(|index| keys[*index].0.clone()).collect()
}

/// The keys of the elements in an order, with the numbers of `map` for the locals: `?` for a
/// local with no partner, `b` for a block.
fn concrete(order: &[usize], keys: &[(String, Vec<Number>)], map: impl Fn(usize) -> Option<usize>) -> Vec<String> {
    order
        .iter()
        .map(|index| {
            let (key, numbers) = &keys[*index];
            let numbers: Vec<String> = numbers
                .iter()
                .map(|number| match number {
                    Number::Local(local) => map(*local).map_or("?".to_string(), |found| found.to_string()),
                    Number::Block(_) => "b".to_string(),
                })
                .collect();
            format!("{key}|{}", numbers.join(","))
        })
        .collect()
}

/// The anchors and the source nodes of the weighted alignment (the plain diff only: a side
/// with keys has no places of one body).
struct Anchors<'r> {
    free: bool,
    ranges: [&'r Ranges; 2],
    bounds: [Option<(String, usize, usize)>; 2],
    /// [R100.5-1] The source node of each element.
    nodes: [Vec<Option<u64>>; 2],
}

impl<'r> Anchors<'r> {
    fn new(free: bool, blocks: [&[usize]; 2], ranges: [&'r Ranges; 2]) -> Self {
        let bounds = [bounds(ranges[0]), bounds(ranges[1])];
        let nodes = if free {
            [
                fingerprints(blocks[0], ranges[0], bounds[0].as_ref()),
                fingerprints(blocks[1], ranges[1], bounds[1].as_ref()),
            ]
        } else {
            [Vec::new(), Vec::new()]
        };
        Self { free, ranges, bounds, nodes }
    }

    /// True when the elements `a` and `b` are at the same offset from the start or from the
    /// end of their bodies, with the same length.
    fn anchored(&self, a: usize, b: usize) -> bool {
        if !self.free {
            return false;
        }
        let (Some(x), Some(y), Some((file_a, start_a, end_a)), Some((file_b, start_b, end_b))) = (
            place_of(&self.ranges[0][a]),
            place_of(&self.ranges[1][b]),
            &self.bounds[0],
            &self.bounds[1],
        ) else {
            return false;
        };
        let same_length = x.end - x.start == y.end - y.start;
        x.file == *file_a
            && y.file == *file_b
            && same_length
            && (x.start.checked_sub(*start_a) == y.start.checked_sub(*start_b) || end_a.checked_sub(x.end) == end_b.checked_sub(y.end))
    }

    /// True when the elements `a` and `b` have the same source node. `None`: a side with no
    /// node for its element.
    fn node(&self, a: usize, b: usize) -> Option<bool> {
        match (self.nodes[0].get(a).copied().flatten(), self.nodes[1].get(b).copied().flatten()) {
            (Some(x), Some(y)) => Some(x == y),
            _ => None,
        }
    }

    /// The weighted alignment of the keys `old` and `new` in the orders `orders`, as pairs of
    /// element indices.
    fn align(&self, old: &[String], new: &[String], orders: [&[usize]; 2]) -> Vec<(usize, usize)> {
        let [old_order, new_order] = orders;
        align_weighted(
            old,
            new,
            |i, j| self.anchored(old_order[i], new_order[j]),
            |i, j| self.node(old_order[i], new_order[j]),
        )
        .into_iter()
        .map(|(i, j)| (old_order[i], new_order[j]))
        .collect()
    }
}

/// Each pair votes for the pairs of its locals; the pairs with the most votes win, one-to-one,
/// with equal types.
fn vote(pairs: &[(usize, usize)], keys: [&[(String, Vec<Number>)]; 2], parsed: [&Parsed; 2], locals: &mut Bijection) {
    let mut votes: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (a, b) in pairs {
        for (x, y) in keys[0][*a].1.iter().zip(&keys[1][*b].1) {
            if let (Number::Local(x), Number::Local(y)) = (x, y) {
                *votes.entry((*x, *y)).or_default() += 1;
            }
        }
    }
    let mut ranked: Vec<((usize, usize), usize)> = votes.into_iter().collect();
    ranked.sort_by(|(p, a), (q, b)| b.cmp(a).then(p.cmp(q)));
    for ((x, y), _) in ranked {
        let typed = parsed[0].locals.get(&x).is_some_and(|ty| parsed[1].locals.get(&y) == Some(ty));
        if typed && !locals.forward.contains_key(&x) && !locals.back.contains_key(&y) {
            locals.add(x, y);
        }
    }
}

/// Pass 1: a pair fits if each of its locals has its partner in the map. The partner of each
/// element of the old side (of `len` elements), and the block targets of the pair.
fn fit_pairs(pairs: &[(usize, usize)], keys: [&[(String, Vec<Number>)]; 2], locals: &Bijection, len: usize) -> (Vec<Option<usize>>, Targets) {
    let mut partner: Vec<Option<usize>> = vec![None; len];
    let mut targets: Targets = vec![Vec::new(); len];
    for &(a, b) in pairs {
        let (old_numbers, new_numbers) = (&keys[0][a].1, &keys[1][b].1);
        let mut fits = old_numbers.len() == new_numbers.len();
        let mut block_pairs = Vec::new();
        for (x, y) in old_numbers.iter().zip(new_numbers) {
            match (x, y) {
                (Number::Local(x), Number::Local(y)) => fits &= locals.forward.get(x) == Some(y),
                (Number::Block(x), Number::Block(y)) => block_pairs.push((*x, *y)),
                _ => fits = false,
            }
        }
        if fits {
            partner[a] = Some(b);
            targets[a] = block_pairs;
        }
    }
    (partner, targets)
}

/// The first element of each block.
fn block_heads(parsed: &Parsed) -> BTreeMap<usize, usize> {
    let mut heads = BTreeMap::new();
    for (index, (_, block)) in parsed.elements.iter().enumerate() {
        heads.entry(*block).or_insert(index);
    }
    heads
}

/// Pass 2: a target goes to a block, and a block starts with its first element. Each target
/// of a pair must go to the first elements of two partner blocks. A pair that breaks this rule
/// differs; the check runs again until no pair changes.
fn drop_broken_targets(partner: &mut [Option<usize>], targets: &[Vec<(usize, usize)>], heads: &[BTreeMap<usize, usize>; 2]) {
    let [old_heads, new_heads] = heads;
    loop {
        let mut changed = false;
        let taken: BTreeSet<usize> = partner.iter().flatten().copied().collect();
        for a in 0..partner.len() {
            if partner[a].is_none() {
                continue;
            }
            // A first element that differs is the place of a change with its own elements (code
            // that a step adds before the old first element): the target fits.
            let fits = targets[a].iter().all(|(x, y)| matches!((old_heads.get(x), new_heads.get(y)), (Some(hx), Some(hy)) if partner[*hx] == Some(*hy) || partner[*hx].is_none() || !taken.contains(hy)));
            if !fits {
                partner[a] = None;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

/// True for each element of the two sides with an equal partner. A folded copy is the same as
/// its use (the use comes later in the list).
fn same_flags(partner: &[Option<usize>], new_len: usize, folded: [&[Option<usize>]; 2]) -> (Vec<bool>, Vec<bool>) {
    let mut same: Vec<bool> = partner.iter().map(Option::is_some).collect();
    let mut same_new = vec![false; new_len];
    for b in partner.iter().flatten() {
        same_new[*b] = true;
    }
    for (same, folded) in [(&mut same, folded[0]), (&mut same_new, folded[1])] {
        for index in (0..folded.len()).rev() {
            if let Some(user) = folded[index] {
                same[index] = same[user];
            }
        }
    }
    (same, same_new)
}

/// [R90.1-1] Step 5: the elements that differ, paired inside each aligned region. The changed
/// pairs and the moved pairs.
fn regions(data: &[Side; 2], aligned: &Aligned, symbols: &[Vec<Vec<Symbol>>; 2], explained: [&BTreeSet<Place>; 2]) -> (Pairs, Pairs) {
    let [old, new] = data;
    let kinds: [Vec<u8>; 2] = [
        (0..old.parsed.elements.len()).map(|index| element_kind(old.parsed, index)).collect(),
        (0..new.parsed.elements.len()).map(|index| element_kind(new.parsed, index)).collect(),
    ];
    let element_texts: [Vec<&str>; 2] = [
        old.parsed.elements.iter().map(|(text, _)| *text).collect(),
        new.parsed.elements.iter().map(|(text, _)| *text).collect(),
    ];
    let out_of_rest = [left_out(old, explained[0]), left_out(new, explained[1])];
    let rest = Rest {
        order: [aligned.order[0].as_slice(), aligned.order[1].as_slice()],
        partner: &aligned.partner,
        same: [old.same, new.same],
        symbols: [symbols[0].as_slice(), symbols[1].as_slice()],
        kinds: [kinds[0].as_slice(), kinds[1].as_slice()],
        texts: [element_texts[0].as_slice(), element_texts[1].as_slice()],
        keys: [aligned.keys[0].as_slice(), aligned.keys[1].as_slice()],
        locals: &aligned.locals.forward,
        explained: [&out_of_rest[0], &out_of_rest[1]],
        types: [&old.parsed.locals, &new.parsed.locals],
    };
    region_pairs(&rest)
}

/// [R100.3-1] The elements that the check of a transformation explains: by their token place.
fn left_out(data: &Side, places: &BTreeSet<Place>) -> BTreeSet<usize> {
    let (ranges, blocks) = (data.ranges, data.blocks);
    if places.is_empty() {
        return BTreeSet::new();
    }
    (0..ranges.len())
        .filter(|index| {
            ranges[near(blocks, ranges, *index)]
                .0
                .as_ref()
                .is_some_and(|place| places.contains(place))
        })
        .collect()
}

/// The elements of a side that differ.
/// The symbols that each element of a side names, and the types whose values it holds (`None`:
/// the record has no such list).
type Named<'a> = (&'a [Vec<Symbol>], Option<&'a [Vec<Symbol>]>);

/// The elements of a side that differ, with their symbols and their held types.
fn differing(data: &Side, named: Named, sources: &[Vec<Group>], jump: &impl Fn(&str) -> bool) -> Vec<Element> {
    (0..data.parsed.elements.len())
        .filter(|i| !data.same[*i])
        .map(|i| element(data, named, sources, jump, i))
        .collect()
}

/// The element `index` of a side, with its symbols, its held types, and its sources.
fn element(data: &Side, named: Named, sources: &[Vec<Group>], jump: &impl Fn(&str) -> bool, index: usize) -> Element {
    let (parsed, blocks, ranges) = (data.parsed, data.blocks, data.ranges);
    let (targets, exit) = branch(parsed.elements[index].0);
    // An element with no range takes the range of [`near`].
    let (tokens, call) = ranges[near(blocks, ranges, index)].clone();
    let text = parsed.elements[index].0;
    let jump = jump(text);
    let glue = jump || text.starts_with("drop(");
    let symbols = named.0.get(index).cloned().unwrap_or_default();
    let holds = named.1.map(|lists| lists.get(index).cloned().unwrap_or_default());
    let sources = sources.get(index).cloned().unwrap_or_default();
    Element {
        tokens,
        call,
        targets,
        exit,
        glue,
        jump,
        symbols,
        holds,
        sources,
    }
}

/// [R97.2-1] The table of the body pair.
fn body_table(data: &[Side; 2], texts: [&str; 2], aligned: &Aligned, changed_pairs: &[(usize, usize)], moved_pairs: &[(usize, usize)]) -> Table {
    let near_ranges = |data: &Side| -> Vec<(Option<Place>, Option<Place>)> {
        (0..data.ranges.len())
            .map(|index| data.ranges[near(data.blocks, data.ranges, index)].clone())
            .collect()
    };
    let mut table_pairs: Vec<(usize, usize, bool)> = aligned.partner.iter().enumerate().filter_map(|(a, b)| Some((a, (*b)?, true))).collect();
    table_pairs.extend(changed_pairs.iter().map(|(a, b)| (*a, *b, false)));
    table_pairs.sort_unstable();
    let decls = |record: &RecordElements| -> Vec<(i64, Option<Place>)> {
        record
            .declarations()
            .into_iter()
            .map(|(kind, places)| (kind, places.into_iter().next()))
            .collect()
    };
    Table {
        texts: texts.map(str::to_string),
        ranges: [near_ranges(&data[0]), near_ranges(&data[1])],
        pairs: table_pairs,
        locals: aligned.locals.forward.iter().map(|(a, b)| (*a, *b)).collect(),
        decls: [decls(data[0].record), decls(data[1].record)],
        same: [data[0].same.to_vec(), data[1].same.to_vec()],
        moved: moved_pairs.to_vec(),
    }
}
