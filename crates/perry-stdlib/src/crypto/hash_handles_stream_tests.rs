//! The Hash / Hmac / Mac stream steps (#15736): what `write()` and `end()`
//! feed the codec, and how a finalized handle answers, as node's
//! `_transform` / `_flush` see it.

use super::*;

fn step(
    step_fn: unsafe extern "C" fn(*mut c_void, &StepIn, &mut StepOut),
    payload: *mut c_void,
    op: StreamOp,
    input: &[u8],
) -> (StepStatus, u32, Vec<u8>) {
    let step_in = StepIn {
        op,
        flush_kind: 0,
        input: input.as_ptr(),
        len: input.len(),
    };
    let mut out = StepOut {
        consumed: 0,
        out: std::ptr::null(),
        out_len: 0,
        status: StepStatus::NEED_INPUT,
        code: 0,
        external_bytes: 0,
    };
    unsafe { step_fn(payload, &step_in, &mut out) };
    if op == StreamOp::WRITE {
        assert_eq!(
            out.consumed,
            input.len(),
            "a write consumes its whole chunk"
        );
    }
    let bytes = if out.out_len == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(out.out, out.out_len) }.to_vec()
    };
    (out.status, out.code, bytes)
}

fn sha256(bytes: &[u8]) -> Vec<u8> {
    let mut state = HashState::Sha256(Sha256::new());
    update_hash_state(&mut state, bytes);
    finalize_hash_state(Some(state), None, None).unwrap()
}

fn hash_step(p: &mut HashPayload, op: StreamOp, input: &[u8]) -> (StepStatus, u32, Vec<u8>) {
    step(
        hash_stream_step,
        p as *mut HashPayload as *mut c_void,
        op,
        input,
    )
}

fn hmac_payload() -> HmacPayload {
    use hmac::KeyInit;
    HmacPayload {
        state: Some(HmacState::Sha256(
            hmac::Hmac::<Sha256>::new_from_slice(b"k").unwrap(),
        )),
        finalized: false,
        stream_out: Vec::new(),
    }
}

fn hmac_step(p: &mut HmacPayload, op: StreamOp, input: &[u8]) -> (StepStatus, u32, Vec<u8>) {
    step(
        hmac_stream_step,
        p as *mut HmacPayload as *mut c_void,
        op,
        input,
    )
}

#[test]
fn digest_streams_are_inline_lazy_transforms() {
    for hooks in [&HASH_STREAM_HOOKS, &HMAC_STREAM_HOOKS, &MAC_STREAM_HOOKS] {
        assert_eq!(hooks.kind, StreamKind::TRANSFORM);
        // node's `_transform` / `_flush` call back synchronously, so the
        // digest is readable before `end()` returns.
        assert_eq!(hooks.timing, StepTiming::INLINE);
        assert!(hooks.lazy);
    }
}

#[test]
fn hash_writes_update_and_end_pushes_the_digest() {
    let mut p = HashPayload::new(HashState::Sha256(Sha256::new()), None);
    assert_eq!(
        hash_step(&mut p, StreamOp::WRITE, b"ab"),
        (StepStatus::NEED_INPUT, 0, Vec::new())
    );
    assert_eq!(
        hash_step(&mut p, StreamOp::WRITE, b"c"),
        (StepStatus::NEED_INPUT, 0, Vec::new())
    );
    let (status, _, digest) = hash_step(&mut p, StreamOp::FINAL, &[]);
    assert_eq!(
        (status, digest.as_slice()),
        (StepStatus::ENDED, sha256(b"abc").as_slice())
    );
    // The stream's end finalizes natively without marking `digest()` called:
    // the first `digest()` returns the same bytes.
    assert!(!p.finalized);
    assert_eq!(p.close_digest(None), sha256(b"abc"));
    // A later write is node's failed native update.
    let (status, code, out) = hash_step(&mut p, StreamOp::WRITE, b"x");
    assert_eq!(
        (status, code, out),
        (StepStatus::ERROR, UPDATE_FAILED_CODE, Vec::new())
    );
}

#[test]
fn hash_end_after_digest_pushes_the_kept_digest() {
    let mut state = HashState::Sha256(Sha256::new());
    update_hash_state(&mut state, b"abc");
    let mut p = HashPayload::new(state, None);
    let digest = p.close_digest(None);
    let (status, _, out) = hash_step(&mut p, StreamOp::FINAL, &[]);
    assert_eq!((status, out), (StepStatus::ENDED, digest));
}

#[test]
fn hmac_end_finalizes_and_a_finalized_hmac_ends_empty() {
    let mut p = hmac_payload();
    hmac_step(&mut p, StreamOp::WRITE, b"abc");
    let (status, _, tag) = hmac_step(&mut p, StreamOp::FINAL, &[]);
    assert_eq!(status, StepStatus::ENDED);
    assert_eq!(perry_hex::encode(&tag)[..16], *"342e519ce0ad6c03");
    assert!(
        p.state.is_none() && p.finalized,
        "end() finalizes the Hmac as digest() does"
    );

    let mut digested = hmac_payload();
    digested.state = None;
    digested.finalized = true;
    assert_eq!(
        hmac_step(&mut digested, StreamOp::FINAL, &[]),
        (StepStatus::ENDED, 0, Vec::new())
    );
    assert_eq!(
        hmac_step(&mut digested, StreamOp::WRITE, b"x").1,
        UPDATE_FAILED_CODE
    );
}

#[test]
fn a_finalized_mac_fails_both_steps() {
    let mut p = MacPayload {
        context: None,
        stream_out: Vec::new(),
    };
    let payload = &mut p as *mut MacPayload as *mut c_void;
    for op in [StreamOp::WRITE, StreamOp::FINAL] {
        let (status, code, _) = step(mac_stream_step, payload, op, b"x");
        assert_eq!((status, code), (StepStatus::ERROR, MAC_FINALIZED_CODE));
    }
}
