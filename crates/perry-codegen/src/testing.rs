//! Test-support surface for `perry-codegen`'s own integration suites.
//!
//! # Why this module exists
//!
//! `crates/perry-codegen/tests/*.rs` are *external consumers* of this crate:
//! cargo builds the library normally and links the suite against it, so
//! `#[cfg(test)]` items — which exist only in the library's own unit-test
//! build — are unreachable from them.
//!
//! That is how #7493 happened. #7370 made native roots (RS4GC statepoints) the
//! default lowering. `NativeRootsPin` was added so a test asserting on
//! shadow-stack IR could SAY so, the in-crate unit tests were repaired with it
//! — and five integration suites, which had no pin to reach for, were left red
//! (`shadow_slot_hygiene` at 0/12) for as long as it took someone to run the
//! nightly-only tier by hand.
//!
//! # Why a cargo feature and not `#[doc(hidden)] pub`
//!
//! Three shapes were available:
//!
//! 1. `#[doc(hidden)] pub` on the pin, unconditionally. Rejected: the pin would
//!    then exist in every shipped `perry` binary, and — worse — the
//!    thread-local read it adds to `rs4gc_enabled()` would be compiled into the
//!    production decision path. A knob that is merely undocumented is still a
//!    knob; this repo's own history (`PERRY_GC_FORCE_EVACUATE`, the `--pressure`
//!    knob) is a list of modes that existed without anyone having decided they
//!    should.
//! 2. Moving the suites' bodies into in-crate `#[cfg(test)]` modules. Correct in
//!    principle (#5960: it would also put them in the per-PR `cargo-test` gate),
//!    but `native_proof_regressions.rs` alone is 14k lines and the repo caps
//!    files at 2000 (`scripts/check/check_file_size.sh`). Not a mechanical move.
//! 3. This: a `testing` cargo feature, enabled **only** by `perry-codegen`'s own
//!    `[dev-dependencies]` entry on itself.
//!
//! Option 3 cannot leak into production behaviour, and the argument is
//! structural rather than a promise:
//!
//! * With `testing` off, `NativeRootsPin`, its backing thread-local, and the
//!   `if let Some(pinned) = …` arm at the top of `rs4gc_enabled()` **do not
//!   exist in the artifact**. They are `#[cfg]`-ed out, not merely private or
//!   unreachable, so there is no symbol to call and no branch to take.
//! * The only manifest edge that turns the feature on is a `[dev-dependencies]`
//!   one. Cargo builds dev-dependencies for test/bench targets only, so
//!   `cargo build`, `cargo build --release` and `--profile dist` never see it.
//! * A production dependency edge that enabled it anyway would be a silent
//!   regression, so it is *gated*, not trusted:
//!   `codegen::helpers::testing_feature_gate_tests` scans every workspace
//!   manifest and fails if any non-dev section enables `perry-codegen`'s
//!   `testing` feature. That test lives in `src/`, so it runs in the per-PR
//!   `cargo-test` job — the tier this whole issue is about not being in.
//!
//! # Using it
//!
//! ```ignore
//! // in crates/perry-codegen/tests/<suite>.rs
//! use perry_codegen::testing::NativeRootsPin;
//!
//! #[test]
//! fn asserts_on_shadow_stack_ir() {
//!     let _pin = NativeRootsPin::shadow();
//!     // … assertions about js_shadow_frame_enter / slot binds …
//! }
//! ```
//!
//! The pin is thread-local and restoring, so it is safe under `cargo test`'s
//! default parallelism: one test's pin cannot retarget another's compile.
//!
//! # What else lives here
//!
//! [`root_slots`] — the reader that attributes emitted root-slot traffic to the
//! alloca it names (#7504). [`temp_slots`] — the reader that states the #6951
//! temp-root emission contract in a form BOTH lowerings satisfy (#7503). Both
//! are here rather than in a `tests/` support module for the same reason
//! `NativeRootsPin` is: the integration suites and this crate's own
//! `#[cfg(test)]` modules need them, and a second copy is a second thing to
//! keep in step.

pub mod root_slots;
pub mod temp_slots;

/// `%reg` -> the text right of `=` on its defining line, within one function.
fn defs(fn_ir: &str) -> std::collections::BTreeMap<&str, &str> {
    fn_ir
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('%'))
        .filter_map(|line| line.split_once(" = "))
        .map(|(reg, def)| (reg.trim(), def.trim()))
        .collect()
}

pub use crate::codegen::helpers::NativeRootsPin;
pub use crate::verify_facts::RepeatedTopLevel;

/// Parse `ll_text` with LLVM and run the module verifier. Integration suites
/// use this to assert a lowering produces well-formed IR (e.g. #11450: code
/// after a static throw must land in a dead block, not name dropped values).
#[cfg(feature = "llvm-inprocess")]
pub fn verify_ir(ll_text: &str, module_name: &str) -> Result<(), String> {
    let context = inkwell::context::Context::create();
    let module = crate::inprocess::parse_ir_text(&context, ll_text, module_name)
        .map_err(|e| format!("{e:#}"))?;
    module.verify().map_err(|e| e.to_string())
}

/// The two targets an IR test asserts when its property holds on every
/// native target: one per architecture and object format. Named in the
/// compile options, so both are checked whatever the host is.
#[cfg(test)]
pub(crate) const NATIVE_TARGETS: [&str; 2] =
    ["x86_64-unknown-linux-gnu", "arm64-apple-macosx15.0.0"];

/// The block a branch to `label` reaches in the function text `f` once the
/// stack check in front of it passes. A body that can recurse only through
/// cold arms checks before those arms (`stack_guard.call` ->
/// `stack_guard.ok` -> the arm, `expr/stack_guard.rs`) wherever the stack
/// limit is read inline: in ELF executables, and for every output kind on
/// Apple arm64.
#[cfg(test)]
pub(crate) fn past_stack_guard(f: &str, label: &str) -> String {
    let mut at = label.to_string();
    while at.starts_with("stack_guard.") {
        let body: Vec<&str> = f
            .lines()
            .skip_while(|l| l.trim_end() != format!("{at}:"))
            .skip(1)
            .take_while(|l| !l.trim_end().ends_with(':'))
            .collect();
        let Some(br) = body.iter().rev().find(|l| l.trim().starts_with("br ")) else {
            break;
        };
        let targets: Vec<&str> = br
            .split("label %")
            .skip(1)
            .map(|t| {
                t.split(|c: char| c == ',' || c.is_whitespace())
                    .next()
                    .unwrap_or("")
            })
            .collect();
        // A guard's branch: overflow (unreachable) or ok; follow ok.
        let Some(next) = targets
            .iter()
            .find(|t| !t.starts_with("stack_guard.overflow."))
        else {
            break;
        };
        at = next.to_string();
    }
    at
}
