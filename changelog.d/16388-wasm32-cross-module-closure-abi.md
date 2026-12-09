- **wasm32: cross-module class-method entries link.** A module that called
  another module's public class method declared its `…__eclo`/`…__clo`
  entry with the i64 closure ABI while the defining module used the pointer
  ABI, so wasm-ld failed with `function signature mismatch`. The declare is
  now retyped like the definition.
