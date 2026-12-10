`native_wasm_v2`, `wasm_memory` and the native payload transport ABI carry no raw-handle debt: every rooted handle reaches its callee through a scoped pointer.
