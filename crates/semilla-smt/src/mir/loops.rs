//! The states of the two loops at the loop head for the step of the induction.

use super::{BTreeMap, CutState, Decls, Frame, Lookup, Side, State, Stop, V, input};

/// The parts that the two states at the loop heads share: the count of the input slots, the
/// map of the loop states, the declarations, and the value of each mapped pair of slots.
pub(super) struct LoopStates<'l> {
    pub(super) base: usize,
    pub(super) map: &'l [(usize, usize)],
    pub(super) decls: &'l mut Decls,
    pub(super) shared: &'l mut BTreeMap<usize, V>,
}

impl LoopStates<'_> {
    /// The state at the loop head for the step of the induction: each mapped pair of slots gets
    /// one new value, each other slot its own new value; a reference keeps its place.
    pub(super) fn state<L: Lookup>(&mut self, side: &Side<L>, cut: &CutState, head: usize, old: bool) -> Result<State, Stop> {
        let mut slots = cut.slots.clone();
        let mut types = cut.types.clone();
        let mut extra_slots = Vec::new();
        let mut extra_types = Vec::new();
        let mut muts = Vec::new();
        for (slot, entry) in slots.iter_mut().enumerate() {
            if matches!(entry, V::Undef | V::Ptr(_)) {
                continue;
            }
            let Some(Some(ty)) = types.get(slot).cloned() else { continue };
            let pair = self.map.iter().position(|(sa, sb)| if old { *sa == slot } else { *sb == slot });
            let value = if let Some(value) = pair.and_then(|index| self.shared.get(&index).cloned()) {
                value
            } else {
                let name = match pair {
                    Some(index) => format!("@loop {index}"),
                    None => format!("@loop {} {slot}", if old { "o" } else { "n" }),
                };
                let value = input(self.decls, &ty, &name, &mut extra_slots, &mut extra_types, &mut muts, 0)?;
                if matches!(value, V::Ptr(_)) || !extra_slots.is_empty() {
                    return Err(Stop("a reference in the state of the loop".into()));
                }
                if let Some(index) = pair {
                    self.shared.insert(index, value.clone());
                }
                value
            };
            *entry = value;
        }
        types.truncate(slots.len());
        // The locals of the top frame follow the input slots (`base`).
        let mut state = State {
            slots,
            types,
            frames: Vec::new(),
            pc: Vec::new(),
            effects: Vec::new(),
            calls: Vec::new(),
            visits: vec![(0, head)],
            serial: 1_000_000,
            sets: Vec::new(),
            trace: Vec::new(),
        };
        state.frames.push(Frame {
            ir: side.ir.clone(),
            base: self.base,
            block: head,
            stmt: 0,
            ret: None,
            name: String::new(),
            id: 0,
            helper: false,
            catch: None,
        });
        Ok(state)
    }
}
