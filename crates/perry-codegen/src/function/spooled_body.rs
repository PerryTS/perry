use super::*;
use crate::function_spool::{FunctionSpool, SpoolSlice};

pub(super) struct SpooledBody {
    pub original: SpoolSlice,
    pub repaired: SpoolSlice,
    pub lowering_bytes: usize,
    pub sealed_name_len: usize,
    pub final_bytes: usize,
    pub repairs: usize,
    calls: crate::gc_call_effects::CallSummary,
    refs: HashSet<String>,
}

impl LlFunction {
    pub(crate) fn set_spool_finalizing(&mut self, phase: Rc<std::cell::Cell<bool>>) {
        self.spool_finalizing = phase;
    }

    pub(crate) fn is_spooled(&self) -> bool {
        self.spooled_body.is_some()
    }
    pub(crate) fn spooled_repairs(&self) -> usize {
        self.spooled_body.as_ref().map_or(0, |body| body.repairs)
    }
    pub(crate) fn spooled_call_summary(&self) -> Option<&crate::gc_call_effects::CallSummary> {
        self.spooled_body.as_ref().map(|body| &body.calls)
    }
    pub(crate) fn spooled_capability_refs(&self) -> Option<&HashSet<String>> {
        self.spooled_body.as_ref().map(|body| &body.refs)
    }

    fn unfinished_body(&self) -> String {
        let mut body = String::new();
        self.for_each_final_line::<std::convert::Infallible>(&mut |line| {
            body.push_str(line);
            body.push('\n');
            Ok(())
        })
        .unwrap_or_else(|e| match e {});
        body
    }

    pub(crate) fn discard_failed_spool_body(&mut self) {
        self.blocks = Vec::new();
        self.entry_allocas = Vec::new();
        self.entry_post_init_setup = Vec::new();
        self.pre_return_void_calls = Vec::new();
        self.pre_return_calls_with = Vec::new();
        self.entry_tls_addresses = Vec::new();
        self.reg_counter.release_completed_storage();
    }

    /// Seal only after every builder for this family has finished. The shell
    /// stays mutable for names, linkage, FnInfo and late header attributes.
    pub(crate) fn spool_completed_body(
        &mut self,
        store: &Arc<FunctionSpool>,
    ) -> anyhow::Result<()> {
        if self.is_spooled() {
            return Ok(());
        }
        let lowering_bytes = self.estimated_ir_bytes();
        let calls = crate::gc_call_effects::summarize_calls(self);
        let original_text = self.unfinished_body();
        let mut refs = HashSet::new();
        crate::module::collect_symbol_refs(&original_text, &mut refs);
        let original = store.append(original_text.as_bytes())?;
        drop(original_text);
        let repairs = crate::root_reload::apply_to_completed_function(self);
        let final_bytes = self.estimated_ir_bytes();
        let repaired = if repairs == 0 {
            original.clone()
        } else {
            store.append(self.unfinished_body().as_bytes())?
        };
        self.spooled_body = Some(SpooledBody {
            original,
            repaired,
            lowering_bytes,
            sealed_name_len: self.name.len(),
            final_bytes,
            repairs,
            calls,
            refs,
        });
        self.discard_failed_spool_body();
        Ok(())
    }
}
