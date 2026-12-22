- **`target-wasi` builds against LLVM 23 again.** The WASI exception-model
  shim (`crates/perry-codegen/src/wasm32/target_options.cpp`) called
  `TargetMachine::getMCAsmInfo()` as LLVM 22's pointer-returning accessor;
  LLVM 23 returns a reference, so every `--features target-wasi` build failed
  in perry-codegen's build script after the move to LLVM 23 (#17418).
