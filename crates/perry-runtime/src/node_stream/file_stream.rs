//! What the file streams of `node:fs` keep in the shared stream record.

use super::*;

/// The id of the file state `stream` was made for.
pub(crate) fn file_stream_id(stream: f64) -> Option<usize> {
    get_hidden_value(stream, Slot::FileStreamId).map(|id| id as usize)
}

pub(crate) fn set_file_stream_id(stream: f64, id: usize) {
    crate::stream_hooks::install_file_stream();
    set_hidden_value(stream, Slot::FileStreamId, id as f64);
}

/// Takes the hooks a subclass of `fs.ReadStream` or `fs.WriteStream` defines.
/// The stream looked its hooks up before it had the prototype of the subclass.
pub(crate) fn adopt_file_stream_overrides(stream: f64) {
    if file_stream_id(stream).is_none() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    for (name, slot) in [
        (crate::runtime_state_key!(b"_read"), hidden_read_key()),
        (crate::runtime_state_key!(b"_write"), hidden_write_key()),
        (crate::runtime_state_key!(b"_writev"), hidden_writev_key()),
        (crate::runtime_state_key!(b"_destroy"), STREAM_DESTROY_KEY),
    ] {
        let hook = name.read_value(stream.get_nanbox_f64());
        if get_hidden_value(stream.get_nanbox_f64(), slot).is_some()
            && user_hook_value(hook).is_some()
        {
            set_hidden_value(stream.get_nanbox_f64(), slot, hook);
        }
    }
}
