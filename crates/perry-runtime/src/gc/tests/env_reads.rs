//! The strings that `process.env.X` keeps are roots.
use super::super::*;
use super::support::*;

#[test]
fn a_kept_environment_read_moves_with_its_string() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    gc_register_mutable_root_scanner(crate::process::scan_process_env_cache_roots_mut);

    const NAME: &str = "PERRY_KEPT_ENVIRONMENT_READ";
    const TEXT: &[u8] = b"a value that is no short string";
    let string =
        |bytes: &[u8]| crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    let value = f64::from_bits(crate::value::JSValue::string_ptr(string(TEXT)).bits());
    let answer = unsafe { crate::process::test_keep_env_read(string(NAME.as_bytes()), value) };
    assert_eq!(answer.to_bits(), value.to_bits());

    let mut before = value.to_bits();
    for _ in 0..2 {
        let _ = gc_collect_minor();
        let kept = crate::process::test_kept_env_read(NAME).expect("still in the table");
        assert_ne!(kept.to_bits(), before, "test premise: the string moved");
        let text = (kept.to_bits() & POINTER_MASK) as *const crate::StringHeader;
        unsafe { assert_string_bytes(text, TEXT) };
        before = kept.to_bits();
        // What reuses the memory of the old copy must not show through.
        for i in 0..2000 {
            string(format!("garbage garbage garbage {i:08}").as_bytes());
        }
    }
}
