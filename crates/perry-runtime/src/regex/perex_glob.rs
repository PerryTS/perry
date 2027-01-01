//! Globs compile into the same GC-owned Perex programs as RegExp. Native
//! filesystem strings are borrowed directly; no JS subject copy is required.
use super::perex_api as api;
use super::perex_memory::MemoryBudget;
use super::perex_owner::{GcProgram, OwnerError};
use super::perex_runtime::{self as host, CaptureMode, EngineError};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use perex::Budget;
use perex::binding::{BoundProgram, BoundSubject, ImmutableSubject, Subject};

#[derive(Debug)]
pub(crate) struct NativeText<'a>(pub(crate) &'a str);
impl ImmutableSubject for NativeText<'_> {
    type Error = OwnerError;
    fn with_subject<T>(&self, f: impl FnOnce(Subject<'_>) -> T) -> Result<T, OwnerError> {
        Ok(f(Subject::Wtf8(self.0.as_bytes())))
    }
}

pub(crate) struct GlobProgram<'s> {
    program: BoundProgram<GcProgram<'s>>,
    root: RuntimeHandle<'s>,
}
impl<'s> GlobProgram<'s> {
    /// A second handle to the program cell: the root of a `GlobProgram` that
    /// goes into a Rust-heap container.
    pub(crate) fn root(&self) -> RuntimeHandle<'s> {
        self.root.dup()
    }

    #[cfg(test)]
    pub(crate) fn program_words_address(&self) -> usize {
        self.program
            .with_view(|p| p.words().as_ptr() as usize)
            .unwrap()
    }
    #[cfg(test)]
    pub(crate) fn new(scope: &'s RuntimeHandleScope, source: &str) -> Result<Self, EngineError> {
        Self::new_with_flags(scope, source, "u")
    }

    /// A program for `source` under RegExp `flags` (`""` matches by UTF-16 code unit).
    pub(crate) fn new_with_flags(
        scope: &'s RuntimeHandleScope,
        source: &str,
        flags: &str,
    ) -> Result<Self, EngineError> {
        let pattern =
            BoundSubject::new(NativeText(source)).map_err(|e| EngineError::Subject(e.error))?;
        let mut budget = Budget::new(api::WORK);
        let memory = MemoryBudget::new(api::SCRATCH_BYTES);
        let program = host::compile(
            scope,
            &pattern,
            super::validate_and_canonicalize_flags(flags),
            &mut budget,
            &memory,
            api::PROGRAM_BYTES,
            &mut host::poll,
        )?;
        let root = program.root();
        let program =
            BoundProgram::new(program, &mut budget).map_err(|e| EngineError::Program(e.error))?;
        Ok(Self { program, root })
    }

    pub(crate) fn is_match(&self, input: &str) -> Result<bool, EngineError> {
        let subject =
            BoundSubject::new(NativeText(input)).map_err(|e| EngineError::Subject(e.error))?;
        self.test(&subject)
    }

    pub(crate) fn test<S: ImmutableSubject<Error = OwnerError>>(
        &self,
        subject: &BoundSubject<S>,
    ) -> Result<bool, EngineError> {
        self.test_with(
            subject,
            &mut Budget::new(api::WORK),
            &MemoryBudget::new(api::SCRATCH_BYTES),
            api::QUANTUM,
            &mut host::poll,
        )
    }

    pub(crate) fn test_with<S: ImmutableSubject<Error = OwnerError>>(
        &self,
        subject: &BoundSubject<S>,
        budget: &mut Budget,
        memory: &MemoryBudget,
        quantum: usize,
        poll: &mut impl FnMut() -> Result<(), EngineError>,
    ) -> Result<bool, EngineError> {
        host::find(
            &self.program,
            subject,
            0,
            CaptureMode::Full,
            crate::regex::perex_runtime::SearchLimits {
                budget,
                memory,
                quantum,
            },
            poll,
        )
        .map(|found| found.is_some())
    }
}

/// Filesystem helpers already return JS abrupt-completion values. Map a
/// Perex resource/error outcome through the common RegExp error boundary;
/// callers propagate it after dropping native filesystem temporaries.
pub(crate) fn js_error(error: EngineError) -> f64 {
    match api::caught(|| api::finish::<()>(Err(error))) {
        Err(EngineError::Abrupt(value)) => value.value(),
        _ => unreachable!("the common error boundary must throw"),
    }
}
