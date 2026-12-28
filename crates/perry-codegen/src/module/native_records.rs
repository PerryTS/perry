//! Completed-function record retention is independent of function-local facts.
//!
//! `FnCtx` must keep its records while lowering: POD materialization and scalar
//! field representation queries read them. Once the function is complete, only
//! explicit module verification and diagnostic artifacts consume the records.

use super::LlModule;
use crate::native_value::NativeRepRecord;

#[derive(Clone, Copy)]
pub(super) struct NativeRepRetention {
    verify: bool,
    retain: bool,
}

impl Default for NativeRepRetention {
    fn default() -> Self {
        // Modules constructed directly outside compile_module retain the old
        // builder behavior. A compilation configures its policy before lowering.
        Self {
            verify: false,
            retain: true,
        }
    }
}

impl NativeRepRetention {
    fn from_modes(verify_option: bool, verify_env: bool, keep_ir: bool, native_reps: bool) -> Self {
        let verify = verify_option || verify_env;
        Self {
            verify,
            retain: verify || keep_ir || native_reps,
        }
    }
}

impl LlModule {
    /// Resolve retention once, before any body is lowered. Environment presence
    /// for artifact modes matches write_native_rep_artifact_if_enabled exactly.
    pub(crate) fn configure_native_rep_retention(&mut self, verify_option: bool) {
        debug_assert!(self.native_rep_records.is_empty());
        self.native_rep_retention = NativeRepRetention::from_modes(
            verify_option,
            std::env::var("PERRY_VERIFY_NATIVE_REGIONS").ok().as_deref() == Some("1"),
            std::env::var_os("PERRY_LLVM_KEEP_IR").is_some(),
            std::env::var_os("PERRY_NATIVE_REPS").is_some(),
        );
    }

    /// Called only after function-local semantic consumers are finished. Dropping
    /// the incoming Vec also frees its records' strings, facts and manifests.
    pub(crate) fn publish_native_rep_records(&mut self, records: Vec<NativeRepRecord>) {
        if self.native_rep_retention.retain {
            self.native_rep_records.extend(records);
        } else {
            self.discarded_native_rep_records += records.len();
            self.discarded_native_rep_inline_bytes +=
                records.capacity() * std::mem::size_of::<NativeRepRecord>();
        }
    }

    /// Only a monotonic range of completed functions is visited, never an
    /// in-progress enclosing body. TEXT spooling retains exact disk bodies;
    /// the other backends retain their typed IR for whole-function passes.
    pub(crate) fn reclaim_completed_functions_since(
        &mut self,
        cursor: &mut usize,
    ) -> anyhow::Result<()> {
        for function in &mut self.functions[*cursor..] {
            if let Some(spool) = &self.function_spool {
                function.spool_completed_body(spool)?;
            } else {
                function.reclaim_emission_storage();
            }
        }
        *cursor = self.functions.len();
        Ok(())
    }

    /// Initializer chunks have interleaved active builders, so a monotonic
    /// module cursor cannot identify their completion. Seal the closed chunk.
    pub(crate) fn seal_completed_initializer(&mut self, index: usize) {
        if let Some(spool) = &self.function_spool {
            if let Err(error) = self.functions[index].spool_completed_body(spool) {
                // These builders cannot return Result. Compilation checks this
                // sticky error before output; discard this completed graph so
                // an unavailable disk never selects an unbounded fallback.
                spool.record_error(error);
                self.functions[index].discard_failed_spool_body();
            }
        } else {
            self.functions[index].reclaim_emission_storage();
        }
    }

    #[cfg(any(test, feature = "native-frontend-host"))]
    pub(crate) fn enable_function_spool(&mut self) -> anyhow::Result<()> {
        assert!(self.functions.is_empty(), "enable spool before emission");
        self.function_spool = Some(crate::function_spool::FunctionSpool::new()?);
        Ok(())
    }
    pub(crate) fn finalize_spooled_functions(&self) {
        self.spool_finalizing.set(true);
    }
    pub(crate) fn has_function_spool(&self) -> bool {
        self.function_spool.is_some()
    }
    pub(crate) fn check_function_spool(&self) -> anyhow::Result<()> {
        if let Some(spool) = &self.function_spool {
            spool.check()?;
        }
        Ok(())
    }

    pub(crate) fn report_native_rep_retention(&self, enabled: bool, module: &str) {
        if enabled {
            if let Some(spool) = &self.function_spool {
                eprintln!(
                    "[perry] codegen: {module}: spooled functions={}, stored bytes={}, largest body read={} bytes",
                    self.functions.iter().filter(|f| f.is_spooled()).count(),
                    spool.bytes_written(),
                    spool.largest_read()
                );
            }
            eprintln!(
                "[perry] codegen: {module}: native records retained={}, discarded={}, discarded Vec inline capacity={} bytes (record size={} bytes; excludes owned heap payloads)",
                self.native_rep_records.len(),
                self.discarded_native_rep_records,
                self.discarded_native_rep_inline_bytes,
                std::mem::size_of::<NativeRepRecord>(),
            );
        }
    }

    pub(crate) fn verify_native_rep_records_enabled(&self) -> bool {
        self.native_rep_retention.verify
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_record_retention_preserves_every_verification_and_artifact_mode() {
        for bits in 0..16 {
            let modes = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
            let policy = NativeRepRetention::from_modes(modes.0, modes.1, modes.2, modes.3);
            assert_eq!(policy.verify, modes.0 || modes.1);
            assert_eq!(policy.retain, bits != 0);
        }
    }

    #[test]
    fn completed_native_records_do_not_affect_generated_ir() {
        let mut ir = Vec::new();
        for retain in [false, true] {
            let mut module = LlModule::new("x86_64-unknown-linux-gnu");
            module.native_rep_retention = NativeRepRetention {
                verify: false,
                retain,
            };
            module
                .define_function("body", crate::types::VOID, vec![])
                .create_block("entry")
                .ret_void();
            module.publish_native_rep_records(vec![
                crate::native_value::typed_clone_rejection_record(
                    "body",
                    "typed_clone",
                    "not_specialized",
                    vec!["preserved diagnostic".into()],
                ),
            ]);
            assert_eq!(module.native_rep_records.len(), usize::from(retain));
            if retain {
                assert_eq!(
                    module.native_rep_records[0].notes[1],
                    "preserved diagnostic"
                );
            } else {
                assert_eq!(module.native_rep_records.capacity(), 0);
            }
            ir.push(module.to_ir());
        }
        assert_eq!(ir[0], ir[1]);
    }
}
