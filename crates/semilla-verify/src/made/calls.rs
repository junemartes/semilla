//! The changed macro calls of a step: the text of their facts, and the rules of an item with no
//! macro for the items that they make.

use semilla_core::{Anchor, Category, Fact, Step, StepReport};
use semilla_syntax::{Edit, EditKind, Item, ItemKind, Workspace};

use super::{Made, Outcome, Shown, call_text, definition_name, is_call, items_of, list_text, std_macro_text};

/// The made items of one side of a change: `None` for no call on the side, `Some(None)` if
/// Semilla cannot list them.
type Side = Option<Option<Vec<Shown>>>;

/// One change of a macro call: the call before the step and the call after it.
struct Change<'a> {
    old: Option<&'a Item>,
    new: Option<&'a Item>,
    /// The fact of the edit, and true if the fact is the fact of this call (not the fact of a
    /// module around it).
    fact: Option<usize>,
    direct: bool,
}

/// Gives the facts of the macro edits their text, and applies the rules of an item with no
/// macro to the items that a changed macro call makes.
///
/// `made` has the expanded code of the tree before the step and of the tree after it. `None`:
/// the oracle cannot give it. Then a changed call "makes items that Semilla cannot list": the
/// fact is in the spotlight, and the API level of a call in library code is `major`.
pub(crate) fn apply(
    step: &Step,
    edits: &[Edit],
    fact_of: &[Option<usize>],
    before: &Workspace,
    after: &Workspace,
    made: Option<&[Made; 2]>,
    report: &mut StepReport,
) -> Outcome {
    let changes = changes_of(edits, fact_of, before, after, report);
    let mut calls = Calls {
        step,
        before,
        after,
        made,
        outcome: Outcome::default(),
    };
    for change in changes {
        calls.apply_change(&change, report);
    }
    calls.outcome
}

/// The changed macro calls of the edits. The fact of a changed macro definition gets its text
/// here.
fn changes_of<'w>(
    edits: &[Edit],
    fact_of: &[Option<usize>],
    before: &'w Workspace,
    after: &'w Workspace,
    report: &mut StepReport,
) -> Vec<Change<'w>> {
    let mut changes: Vec<Change> = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        let whole = |anchor: &Option<Anchor>| anchor.as_ref().is_some_and(|anchor| anchor.path.is_empty());
        let old = edit
            .before
            .as_ref()
            .filter(|_| whole(&edit.before))
            .and_then(|anchor| before.items.get(&anchor.item));
        let new = edit
            .after
            .as_ref()
            .filter(|_| whole(&edit.after))
            .and_then(|anchor| after.items.get(&anchor.item));
        let fact = fact_of.get(index).copied().flatten();
        // The fact of the item itself: the text names the item.
        let own = |item: &Item, report: &StepReport| {
            fact.and_then(|fact| report.facts.get(fact))
                .is_some_and(|fact| fact.part == "edit" && fact.at.as_ref().is_some_and(|at| at.item == item.path && at.path.is_empty()))
        };
        let (old, new) = match edit.kind {
            EditKind::ItemAdded => (None, new),
            EditKind::ItemRemoved => (old, None),
            EditKind::Docs | EditKind::Comment | EditKind::Attrs | EditKind::Visibility => continue,
            _ if edit.text_before.is_some() && edit.text_after.is_some() => (old, new),
            _ => continue,
        };
        let Some(item) = new.or(old) else { continue };
        if item.kind != ItemKind::Macro {
            // An added or removed module: each macro call in it follows the rules, and the
            // fact of the module keeps its text.
            if old.is_some() != new.is_some() {
                let ws = if new.is_some() { after } else { before };
                let prefix = format!("{}::", item.path);
                for call in ws.items.values().filter(|call| is_call(call) && call.path.starts_with(&prefix)) {
                    changes.push(Change {
                        old: old.map(|_| call),
                        new: new.map(|_| call),
                        fact,
                        direct: false,
                    });
                }
            }
            continue;
        }
        let direct = own(item, report);
        if crate::owners::is_macro_definition(item) {
            if direct && let Some(fact) = fact.and_then(|fact| report.facts.get_mut(fact)) {
                name_definition(fact, item, before, after);
            }
            continue;
        }
        if old.is_some_and(|item| !is_call(item)) || new.is_some_and(|item| !is_call(item)) {
            continue;
        }
        changes.push(Change { old, new, fact, direct });
    }
    changes
}

/// The text of the fact of an added, removed, or changed macro definition names the macro.
fn name_definition(fact: &mut Fact, item: &Item, before: &Workspace, after: &Workspace) {
    let name = definition_name(item);
    let path = format!("`{}`", item.path);
    // The text with no public API note at its end.
    let plain = fact.description.split(" (the public API ").next().unwrap_or_default().to_string();
    if plain == format!("added {path}") {
        fact.description = format!("added macro `{name}`{}", std_macro_text(&name, item, after, true));
    } else if plain == format!("removed {path}") {
        fact.description = format!("removed macro `{name}`{}", std_macro_text(&name, item, before, false));
    } else if let Some(rest) = fact.description.strip_prefix("changed macro or signature ") {
        fact.description = format!("changed macro `{name}`: {rest}");
    }
}

/// The text of the fact of a changed call, with its made items.
fn call_fact_text(change: &Change, olds: &Side, news: &Side, name: &str) -> Option<String> {
    match (olds, news) {
        (None, Some(new)) => Some(format!("added macro call `{name}` ({})", list_text(new.as_deref(), "makes"))),
        (Some(old), None) => Some(format!("removed macro call `{name}` ({})", list_text(old.as_deref(), "made"))),
        (Some(old), Some(new)) => {
            // Design 54.7: the two sides are the full texts of the call.
            let (old_side, new_side) = crate::edits::sides(&change.old.map_or_default(call_text), name);
            let sides = format!("changed macro call `{old_side}` → `{new_side}`");
            let (made, makes) = (list_text(old.as_deref(), "made"), list_text(new.as_deref(), "makes"));
            Some(if made.strip_prefix("made") == makes.strip_prefix("makes") {
                format!("{sides} ({makes})")
            } else {
                format!("{sides} ({made}; {makes})")
            })
        }
        (None, None) => None,
    }
}

/// The made items of a changed call that one side has and the other side does not have.
struct CallItems<'c> {
    call: &'c Item,
    /// The text of the call after the step (or before it, for a removed call).
    name: &'c str,
    /// The text of the call before the step.
    old_name: &'c str,
    added: &'c [&'c Shown],
    removed: &'c [&'c Shown],
}

impl CallItems<'_> {
    /// An item of the source that a macro call makes now, or the reverse (batch 7b, part
    /// 5.1). The item is not removed and not added: its fact names the macro call. The
    /// compare of its body, if it has one, is the compare of the fact.
    fn name_wrapped_facts(&self, report: &mut StepReport) {
        let wrapped = |item: &Shown, word: &str| -> Option<String> {
            let mut words = item.label.split_whitespace().rev();
            let (ident, kind) = (words.next()?, words.next()?);
            // The made item is in the module of the macro call.
            let module = self.call.path.rsplit_once("::").map(|(module, _)| module)?;
            ["fn", "struct", "enum", "union", "trait", "type", "const", "static"]
                .contains(&kind)
                .then(|| format!("{word} `{module}::{ident}`"))
        };
        let macro_name = |text: &str| format!("{}!", text.split('!').next().unwrap_or(text).trim());
        for (items, word, call_name) in [(self.added, "removed", self.name), (self.removed, "added", self.old_name)] {
            for head in items.iter().filter_map(|item| wrapped(item, word)) {
                let whole = |fact: &Fact| fact.description == head || fact.description.starts_with(&format!("{head} ("));
                let Some(fact) = report
                    .facts
                    .iter_mut()
                    .find(|fact| matches!(fact.category, Category::Added | Category::Removed) && whole(fact))
                else {
                    continue;
                };
                let path = head.split('`').nth(1).unwrap_or_default().to_string();
                fact.description = if word == "removed" {
                    format!("`{path}` comes from the macro call `{}` now", macro_name(call_name))
                } else {
                    format!(
                        "`{path}` came from the macro call `{}` before, and it is an item of the source now",
                        macro_name(call_name)
                    )
                };
                fact.category = Category::Macro;
            }
        }
    }
}

/// The inputs of the pass, and its result.
struct Calls<'a> {
    step: &'a Step,
    before: &'a Workspace,
    after: &'a Workspace,
    made: Option<&'a [Made; 2]>,
    outcome: Outcome,
}

impl Calls<'_> {
    /// Applies the rules of an item with no macro to the items of one changed call.
    fn apply_change(&mut self, change: &Change, report: &mut StepReport) {
        let olds = change.old.map(|call| items_of(call, self.made.map(|made| &made[0])));
        let news = change.new.map(|call| items_of(call, self.made.map(|made| &made[1])));
        let call = change.new.or(change.old).expect("a change has a call");
        let name = call_text(call);
        // The text of the fact.
        if change.direct
            && let Some(index) = change.fact
            && let Some(fact) = report.facts.get_mut(index)
        {
            let text = call_fact_text(change, &olds, &news, &name);
            let known = fact.description.starts_with("added `")
                || fact.description.starts_with("removed `")
                || fact.description.starts_with("changed macro or signature ");
            if let Some(text) = text.filter(|_| known) {
                fact.description = text;
                self.outcome.listed.insert(index);
            }
        }
        // The rules of an item with no macro.
        let mut whys: Vec<String> = Vec::new();
        let sides = [olds.as_ref(), news.as_ref()];
        if sides.iter().flatten().any(|side| side.is_none()) {
            self.unlisted(change, call, &name, &mut whys);
        }
        let empty = Vec::new();
        let old_items = olds.as_ref().and_then(|side| side.as_ref()).unwrap_or(&empty);
        let new_items = news.as_ref().and_then(|side| side.as_ref()).unwrap_or(&empty);
        let added: Vec<&Shown> = new_items.iter().filter(|item| !old_items.iter().any(|old| old.key == item.key)).collect();
        let removed: Vec<&Shown> = old_items.iter().filter(|item| !new_items.iter().any(|new| new.key == item.key)).collect();
        // A removed item names the call of the tree before the step.
        let old_name = change.old.map_or_else(|| name.clone(), call_text);
        let items = CallItems {
            call,
            name: &name,
            old_name: &old_name,
            added: &added,
            removed: &removed,
        };
        self.removed_lines(&items);
        items.name_wrapped_facts(report);
        self.added_lines(&items, &mut whys);
        self.unsafe_and_implicit(&items, &mut whys);
        if whys.is_empty() {
            return;
        }
        self.spotlight_fact(change, call, &name, whys.join("; "), report);
    }

    /// A call whose made items Semilla cannot list: a cause of the spotlight, and a public API
    /// line for a call in library code.
    fn unlisted(&mut self, change: &Change, call: &Item, name: &str, whys: &mut Vec<String>) {
        whys.push(format!("the macro call `{name}` makes items that Semilla cannot list"));
        // [R114-2] A unit of a library builds the call, by the compiler.
        let tree = if change.new.is_some() { self.after } else { self.before };
        let item_of_api = crate::records::place_units(tree, call).is_ok_and(|units| units.library);
        let line = format!("macro call `{name}`: it makes items that Semilla cannot list (the public API can change)");
        if item_of_api && !self.outcome.major.contains(&line) {
            self.outcome.major.push(line);
        }
    }

    /// The public API line of each removed public item.
    fn removed_lines(&mut self, items: &CallItems) {
        for item in items.removed {
            let line = format!("removed `{}` (the macro call `{}` made it)", item.label, items.old_name);
            if item.public && !self.outcome.major.contains(&line) {
                self.outcome.major.push(line);
            }
        }
    }

    /// The public API line of each added public item, and the attributes of the added items.
    fn added_lines(&mut self, items: &CallItems, whys: &mut Vec<String>) {
        let name = items.name;
        for item in items.added {
            let line = format!("added `{}` (the macro call `{name}` makes it)", item.label);
            if item.public && !self.outcome.minor.contains(&line) {
                self.outcome.minor.push(line);
            }
            if !item.attributes.is_empty() {
                let names = item.attributes.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
                whys.push(format!(
                    "a new item with an attribute that can change the behavior: {names} on `{}`, which the macro call `{name}` makes",
                    item.label
                ));
            }
        }
    }

    /// The spotlight lines of the added and removed items with unsafe code or an implicit call.
    fn unsafe_and_implicit(&mut self, items: &CallItems, whys: &mut Vec<String>) {
        let call = items.call;
        for (item, word, name) in items
            .added
            .iter()
            .map(|item| (item, "makes", items.name))
            .chain(items.removed.iter().map(|item| (item, "made", items.old_name)))
        {
            if item.has_unsafe {
                let line = format!("unsafe code: {} (the macro call `{name}` {word} `{}`)", call.path, item.label);
                if !self.outcome.spotlight.contains(&line) {
                    self.outcome.spotlight.push(line);
                }
            }
            if let Some(trait_name) = &item.implicit {
                whys.push(format!("an implicit call: the macro call `{name}` {word} `{}`. The compiler calls `{trait_name}` with no call in the text, so the MIR of the callers does not show the change", item.label));
                let line = format!(
                    "implicit call: {} (the macro call `{name}` {word} `{}`; the MIR of the callers does not show it)",
                    call.path, item.label
                );
                if !self.outcome.spotlight.contains(&line) {
                    self.outcome.spotlight.push(line);
                }
            }
        }
    }

    /// Puts the fact of the change in the spotlight with the causes `why`. A change with no
    /// fact (a claim owns the edit) gets a new fact.
    fn spotlight_fact(&self, change: &Change, call: &Item, name: &str, why: String, report: &mut StepReport) {
        let step = self.step;
        if let Some(fact) = change.fact.and_then(|index| report.facts.get_mut(index)) {
            let known = fact.spotlight_why.take();
            fact.spotlight_why = Some(match known {
                Some(known) if known.contains(&why) => known,
                Some(known) => format!("{known}; {why}"),
                None => why,
            });
            if !fact.spotlight {
                fact.spotlight = true;
            }
            if fact.reason.is_none() {
                fact.reason = step
                    .reasons
                    .get(&fact.reason_place())
                    .cloned()
                    .or_else(|| step.reasons.get(&call.path).cloned());
            }
        } else {
            // A claim owns the edit: the made items get a fact of their own.
            let id = format!("f{}", report.facts.len() + 1);
            report.facts.push(Fact {
                id,
                at: Some(Anchor::item(&call.path)),
                file: Some(call.file.clone()),
                part: "macro call".into(),
                description: format!("items of the macro call `{name}`"),
                status: "derived".into(),
                category: Category::Macro,
                spotlight: true,
                spotlight_why: Some(why),
                reason: step.reasons.get(&call.path).cloned(),
                ..Default::default()
            });
        }
    }
}
