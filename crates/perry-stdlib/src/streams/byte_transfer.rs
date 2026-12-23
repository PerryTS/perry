//! TransferArrayBuffer at the byte-stream entry points, with the errors Node
//! throws for each refusal of `perry_runtime::buffer::transfer_view`.

use super::*;
use perry_runtime::buffer::{transfer_view, TransferAs, TransferRefusal, UNTRANSFERABLE_MESSAGE};

/// Node's `ERR_INVALID_ARG_VALUE` tail: `util.inspect(value)`, cut at 128
/// characters.
pub(super) unsafe fn received(value: f64) -> String {
    let inspected = perry_runtime::builtins::js_util_inspect(value, f64::from_bits(TAG_UNDEFINED));
    let text = super::readable::js_string_value_to_string(inspected, false).unwrap_or_default();
    match text.char_indices().nth(128) {
        Some((cut, _)) => format!("{}...", &text[..cut]),
        None => text,
    }
}

/// Node's ERR_INVALID_ARG_TYPE for a `value` that is no view.
pub(super) unsafe fn not_a_view_error(value: f64, arg: &str) -> perry_runtime::error::CoreError {
    let received = perry_runtime::validators::js_runtime_describe_received(value);
    let received = super::readable::js_string_value_to_string(received, false).unwrap_or_default();
    let message = format!(
        "The \"{arg}\" argument must be an instance of Buffer, TypedArray, or DataView. Received {received}"
    );
    stream_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

/// The error a refused transfer raises. `arg` names the argument in Node's
/// messages (`chunk` for enqueue, `view` for read and respondWithNewView).
unsafe fn refusal_error(
    refusal: TransferRefusal,
    value: f64,
    arg: &str,
) -> perry_runtime::error::CoreError {
    match refusal {
        TransferRefusal::NotAView => not_a_view_error(value, arg),
        TransferRefusal::Detached | TransferRefusal::Empty => {
            let message = if arg == "chunk" {
                "Invalid state: chunk ArrayBuffer is zero-length or detached"
            } else {
                "Invalid state: View or Viewed ArrayBuffer is zero-length or detached"
            };
            stream_type_error_with_code(message, "ERR_INVALID_STATE")
        }
        TransferRefusal::Shared => {
            let message = format!(
                "The argument '{arg}' must not be backed by a SharedArrayBuffer. Received {}",
                received(value)
            );
            stream_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE")
        }
        TransferRefusal::Untransferable => stream_type_error(UNTRANSFERABLE_MESSAGE),
    }
}

/// What `enqueue(chunk)` checks of its argument before the stream's state.
pub(super) unsafe fn validate_enqueued_chunk(chunk: f64) {
    let refusal = if super::byob::view_class(chunk.to_bits()).is_none() {
        perry_runtime::exception::throw_core(not_a_view_error(chunk, "buffer"))
    } else if perry_runtime::buffer::is_shared_view(chunk) {
        TransferRefusal::Shared
    } else if perry_runtime::buffer::view_extent(chunk).is_none_or(|(_, len, _)| len == 0) {
        TransferRefusal::Empty
    } else {
        return;
    };
    perry_runtime::exception::throw_core(refusal_error(refusal, chunk, "chunk"))
}

/// `enqueue(chunk)` on a byte stream: the queue entry is a Uint8Array over the
/// transferred buffer; the program's chunk is detached.
pub(super) unsafe fn transfer_enqueued_chunk(chunk: f64) -> u64 {
    match transfer_view(chunk, TransferAs::Uint8Array) {
        Ok(view) => view.to_bits(),
        Err(refusal) => {
            perry_runtime::exception::throw_core(refusal_error(refusal, chunk, "chunk"))
        }
    }
}

/// `read(view)` / `respondWithNewView(view)`: the same view class over the
/// transferred buffer, or the error to reject or throw with.
pub(super) unsafe fn transfer_byob_view(view: f64) -> Result<u64, perry_runtime::error::CoreError> {
    transfer_view(view, TransferAs::Same)
        .map(f64::to_bits)
        .map_err(|refusal| refusal_error(refusal, view, "view"))
}
