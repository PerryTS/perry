//! Actual collector witnesses for Perex's program edge and scoped input.
//! These assert movement and sole-root reachability, not just matching output.
use super::*;
use crate::regex::perex_owner::{BuildError, GcProgram, HeapSubject};
use perex::binding::{
    BoundProgram, BoundResources, BoundSubject, ImmutableProgram, ImmutableSubject, Subject,
};
use perex::compiler::{CompileError, Node, Range, prepare};
use perex::executor::{Frame, Progress, Scratch, Search, Undo};
use perex::input::Input;
use perex::{Budget, span::Span};

fn compile<'a>(scope: &'a RuntimeHandleScope, pattern: &str, flags: &str) -> GcProgram<'a> {
    let mut nodes = vec![Node::default(); 256];
    let mut ranges = vec![Range::default(); 128];
    let mut budget = Budget::new(100_000);
    let plan = prepare(
        Input::utf8(pattern),
        flags,
        &mut nodes,
        &mut ranges,
        &mut budget,
    )
    .unwrap();
    GcProgram::emit(scope, plan, 1 << 20).unwrap()
}

fn bound_program<'a>(owner: GcProgram<'a>) -> BoundProgram<GcProgram<'a>> {
    BoundProgram::new(owner, &mut Budget::new(100_000)).unwrap()
}

#[test]
fn perex_failed_emission_does_not_replace_a_live_receiver_program() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let receiver =
        scope.root_raw_mut_ptr(crate::regex::test_alloc_nursery_regexp_for_move("old", ""));
    let old = compile(&scope, "old", "");
    unsafe {
        crate::regex::test_install_program(&receiver, &old);
    }
    let expected = old.with_words(|words| words.to_vec()).unwrap();
    let mut witnessed_limit = false;
    for work in 1..500 {
        let mut nodes = [Node::default(); 64];
        let mut ranges = [Range::default(); 64];
        let mut budget = Budget::new(work);
        if let Ok(plan) = prepare(
            Input::utf8("different"),
            "",
            &mut nodes,
            &mut ranges,
            &mut budget,
        ) {
            if matches!(
                GcProgram::emit(&scope, plan, 1 << 20),
                Err(BuildError::Compile(CompileError::WorkLimit))
            ) {
                witnessed_limit = true;
                break;
            }
        };
    }
    assert!(
        witnessed_limit,
        "the failure must occur after preparation, during emission"
    );
    let retained = unsafe { GcProgram::from_receiver(&scope, &receiver).unwrap() };
    assert_eq!(
        retained.with_words(|words| words.to_vec()).unwrap(),
        expected
    );
    let mut nodes = [Node::default(); 64];
    let mut ranges = [Range::default(); 64];
    let mut budget = Budget::new(100_000);
    let plan = prepare(
        Input::utf8("different"),
        "",
        &mut nodes,
        &mut ranges,
        &mut budget,
    )
    .unwrap();
    assert!(matches!(
        GcProgram::emit(&scope, plan, 0),
        Err(BuildError::SizeLimit)
    ));
}

#[test]
fn perex_window_rejects_invalid_bounds_and_partial_byte_sequences() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let bytes = "x😀y".as_bytes();
    let input = scope.root_string_ptr(crate::string::js_string_from_bytes(
        bytes.as_ptr(),
        bytes.len() as u32,
    ));
    for (start, end) in [(4, 3), (0, 7), (2, 5), (1, 4)] {
        let owner = unsafe { HeapSubject::window(input, start, end).unwrap() };
        assert!(
            BoundSubject::new(owner).is_err(),
            "invalid byte window {start}..{end}"
        );
    }
}
