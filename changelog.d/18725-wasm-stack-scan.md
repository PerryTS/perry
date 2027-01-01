WebAssembly programs (`--target wasi`, preview 1 and 2) use the same garbage collector as native ones and no longer keep a shadow stack. The collector reads the stack in linear memory; the compiler stores a value there only where a call can start a collection.

On WebAssembly a collection starts at a loop, at a function entry or when compiled code needs new memory, never inside a runtime function.
