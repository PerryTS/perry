//! Scalar weak edges owned by the shape: reverse key-add and forward integrity.
//! Neither kind roots a target. Every publisher resolves the live IDs.
use super::extras::{SpreadEdges, SpreadStep, SpreadTarget};
use super::*;

use crate::codegen_abi::LayoutWord;
impl ShapeRecord {
    #[inline]
    pub(in super::super) fn field_define_target(&self) -> LayoutWord {
        if !self.has_boxed_extras() {
            return LayoutWord(0);
        }
        LayoutWord(unsafe { &*self.extras_ptr() }.field_define_target)
    }

    #[cold]
    pub(in super::super) fn note_field_define_target(&mut self, target: LayoutWord) {
        self.note_handle_carrier(target);
        if !self.has_boxed_extras() {
            let parent = self.rollback_parent();
            self.extras = new_extras(&[], &[]);
            self.note_rollback_parent(parent);
        }
        unsafe { &mut *self.extras_ptr() }.field_define_target = target.0;
    }

    /// Unrestricted records answer from their existing packed word alone.
    #[inline]
    pub(in super::super) fn integrity_flags(&self) -> u16 {
        if self.flags_and_kind & RECORD_HAS_INTEGRITY == 0 {
            return 0;
        }
        debug_assert!(self.has_boxed_extras());
        // SAFETY: publication sets the bit only after initializing this box.
        unsafe { &*self.extras_ptr() }.integrity_flags
    }

    /// Cold identity publication preserves the existing extension and weak edges.
    #[cold]
    pub(in super::super) fn set_integrity_flags(&mut self, flags: u16) {
        if flags == 0 {
            self.flags_and_kind &= !RECORD_HAS_INTEGRITY;
            return;
        }
        if !self.has_boxed_extras() {
            let parent = self.rollback_parent();
            self.extras = new_extras(&[], &[]);
            self.note_rollback_parent(parent);
        }
        unsafe { &mut *self.extras_ptr() }.integrity_flags = flags;
        self.flags_and_kind |= RECORD_HAS_INTEGRITY;
    }

    #[inline]
    pub(super) fn has_boxed_extras(&self) -> bool {
        self.extras != 0 && self.extras & 1 == 0
    }

    pub(in super::super) fn rollback_parent(&self) -> LayoutWord {
        if self.extras & 1 != 0 {
            return LayoutWord((self.extras >> 1) as u32);
        }
        if self.extras == 0 {
            return LayoutWord(0);
        }
        // SAFETY: this live record owns the extension.
        LayoutWord(
            unsafe { &*self.extras_ptr() }
                .rollback_parent
                .load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    pub(in super::super) fn note_rollback_parent(&mut self, parent: LayoutWord) {
        self.note_handle_carrier(parent);
        if !self.has_boxed_extras() {
            self.extras = (u64::from(parent.0) << 1) | 1;
            return;
        }
        // SAFETY: this live record owns the extension.
        unsafe { &*self.extras_ptr() }
            .rollback_parent
            .store(parent.0, std::sync::atomic::Ordering::Relaxed);
    }
    /// The weak delete edge for key position `position` (`ShapeSteps::delete`),
    /// or 0 when none was written.
    #[inline]
    pub(in super::super) fn delete_target(&self, position: u32) -> LayoutWord {
        if !self.has_boxed_extras() {
            return LayoutWord(0);
        }
        // SAFETY: this live record owns the extension.
        let extras = unsafe { &*self.extras_ptr() };
        LayoutWord(
            extras
                .steps
                .as_ref()
                .and_then(|t| t.delete.get(position as usize))
                .map_or(0, |w| w.load(std::sync::atomic::Ordering::Relaxed)),
        )
    }

    /// Write the weak delete edge for key position `position` of this
    /// `count`-key shape. Cold: the first named delete of that key from
    /// this shape. A plain record acquires the extension, preserving its
    /// scalar rollback edge; the per-position box is sized once.
    #[cold]
    #[inline(never)]
    pub(in super::super) fn note_delete_target(
        &mut self,
        position: u32,
        count: u32,
        target: LayoutWord,
    ) {
        debug_assert!(position < count);
        if !self.has_boxed_extras() {
            let parent = self.rollback_parent();
            self.extras = new_extras(&[], &[]);
            self.note_rollback_parent(parent);
        }
        // SAFETY: this live record owns the extension.
        let extras = unsafe { &mut *self.extras_ptr() };
        let steps = extras.steps.get_or_insert_with(Box::default);
        if steps.delete.is_empty() {
            steps.delete = (0..count)
                .map(|_| std::sync::atomic::AtomicU32::new(0))
                .collect();
        }
        steps.delete[position as usize].store(target.0, std::sync::atomic::Ordering::Relaxed);
    }

    /// The weak fill-last edge for key position `position`
    /// (`ShapeSteps::fill_last`), or 0 when none was written.
    #[inline]
    pub(in super::super) fn fill_last_target(&self, position: u32) -> LayoutWord {
        if !self.has_boxed_extras() {
            return LayoutWord(0);
        }
        // SAFETY: this live record owns the extension.
        let extras = unsafe { &*self.extras_ptr() };
        LayoutWord(
            extras
                .steps
                .as_ref()
                .and_then(|t| t.fill_last.get(position as usize))
                .map_or(0, |w| w.load(std::sync::atomic::Ordering::Relaxed)),
        )
    }

    /// Write the weak fill-last edge for key position `position` of this
    /// `count`-key shape. Cold: the first out-of-order fill of that key from
    /// this shape. As [`Self::note_delete_target`].
    #[cold]
    #[inline(never)]
    pub(in super::super) fn note_fill_last_target(
        &mut self,
        position: u32,
        count: u32,
        target: LayoutWord,
    ) {
        debug_assert!(position < count);
        if !self.has_boxed_extras() {
            let parent = self.rollback_parent();
            self.extras = new_extras(&[], &[]);
            self.note_rollback_parent(parent);
        }
        // SAFETY: this live record owns the extension.
        let extras = unsafe { &mut *self.extras_ptr() };
        let steps = extras.steps.get_or_insert_with(Box::default);
        if steps.fill_last.is_empty() {
            steps.fill_last = (0..count)
                .map(|_| std::sync::atomic::AtomicU32::new(0))
                .collect();
        }
        steps.fill_last[position as usize].store(target.0, std::sync::atomic::Ordering::Relaxed);
    }

    /// This record's own spread edges (`ShapeSteps::spreads`).
    #[inline]
    fn spread_edges(&self) -> Option<&SpreadEdges> {
        if !self.has_boxed_extras() {
            return None;
        }
        // SAFETY: this live record owns the extension.
        let steps = unsafe { &*self.extras_ptr() }.steps.as_ref()?;
        (steps.spreads.owner == self.layout_word.0).then_some(&steps.spreads)
    }

    #[inline]
    pub(in super::super) fn spread_target(&self, step: SpreadStep) -> Option<SpreadTarget> {
        self.spread_edges()?.targets.get(&step).copied()
    }

    /// The layouts the spread edges without a prefix keep, as
    /// [`Self::owned_handles`].
    pub(in super::super) fn spread_targets(&self) -> impl Iterator<Item = LayoutWord> + '_ {
        self.spread_steps()
            .filter(|(prefix, _)| prefix.0 == 0)
            .map(|(_, target)| target)
    }

    /// The prefix layout and the target of every spread edge. Only an object
    /// on the prefix can take the step, so the edge keeps its target while the
    /// prefix layout lives.
    pub(in super::super) fn spread_steps(
        &self,
    ) -> impl Iterator<Item = (LayoutWord, LayoutWord)> + '_ {
        self.spread_edges()
            .into_iter()
            .flat_map(|edges| &edges.targets)
            .map(|(step, target)| (LayoutWord(step.prefix), target.layout))
    }

    /// Forget the spread edges that a prune left without an end.
    pub(in super::super) fn drop_dead_spread_edges(&mut self) {
        if self
            .spread_edges()
            .is_none_or(|edges| edges.targets.is_empty())
        {
            return;
        }
        // SAFETY: the edges found above are in this record's extension.
        let extras = unsafe { &mut *self.extras_ptr() };
        if let Some(steps) = extras.steps.as_mut() {
            let targets = &mut steps.spreads.targets;
            let present = |word| ShapeSlab::agent_record_for_word_present(word).is_some();
            targets.retain(|step, target| {
                present(target.layout) && (step.prefix == 0 || present(LayoutWord(step.prefix)))
            });
            if targets.len() * 4 < targets.capacity() {
                targets.shrink_to_fit();
            }
        }
    }

    /// Write a spread edge.
    #[cold]
    #[inline(never)]
    pub(in super::super) fn note_spread_target(&mut self, step: SpreadStep, target: SpreadTarget) {
        self.note_handle_carrier(target.layout);
        if !self.has_boxed_extras() {
            let parent = self.rollback_parent();
            self.extras = new_extras(&[], &[]);
            self.note_rollback_parent(parent);
        }
        // SAFETY: this live record owns the extension.
        let extras = unsafe { &mut *self.extras_ptr() };
        let edges = &mut extras.steps.get_or_insert_with(Box::default).spreads;
        if edges.owner != self.layout_word.0 {
            edges.owner = self.layout_word.0;
            edges.targets.clear();
        }
        edges.targets.insert(step, target);
    }

    pub(in super::super) fn integrity_target(&self, level: usize) -> LayoutWord {
        if !self.has_boxed_extras() {
            return LayoutWord(0);
        }
        LayoutWord(unsafe { &*self.extras_ptr() }.integrity_targets[level])
    }

    pub(in super::super) fn note_integrity_target(&mut self, level: usize, target: LayoutWord) {
        self.note_handle_carrier(target);
        if !self.has_boxed_extras() {
            let parent = self.rollback_parent();
            self.extras = new_extras(&[], &[]);
            self.note_rollback_parent(parent);
        }
        unsafe { &mut *self.extras_ptr() }.integrity_targets[level] = target.0;
    }
}

/// Integrity is exact shape identity. Keep the ordinary hash unchanged.
#[inline]
pub(in super::super) fn integrity_facts_key(facts: u64, flags: u16) -> u64 {
    perry_abi::facts::integrity_facts_key(facts, flags)
}

impl ShapeRecord {
    /// A stored local handle is readable for as long as this owner survives.
    pub(in super::super) fn note_handle_carrier(&self, word: LayoutWord) {
        if self.layout_word != LayoutWord(0) && super::super::is_layout_word(word.0) {
            unsafe {
                super::super::note_cache_carrier(super::super::shape_descriptor_for_word(word));
            }
        }
    }
    pub(in super::super) fn owned_handles(&self) -> [LayoutWord; 6] {
        [
            self.rollback_parent(),
            self.created_birth_shape(),
            self.field_define_target(),
            self.integrity_target(0),
            self.integrity_target(1),
            self.integrity_target(2),
        ]
    }

    /// Image replay (R1, pass 2): set the handles `owned_handles` lists, in its order (0: none).
    #[cfg(test)]
    pub(in super::super) fn snap_image_set_handles(&mut self, h: [LayoutWord; 6]) {
        let [rollback, birth, define, i0, i1, i2] = h;
        if rollback.0 != 0 {
            self.note_rollback_parent(rollback);
        }
        if birth.0 != 0 {
            self.note_created_birth_shape(birth);
        }
        if define.0 != 0 {
            self.note_field_define_target(define);
        }
        for (level, t) in [i0, i1, i2].into_iter().enumerate() {
            if t.0 != 0 {
                self.note_integrity_target(level, t);
            }
        }
    }
}
