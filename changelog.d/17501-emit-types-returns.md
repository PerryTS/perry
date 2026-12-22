- **`--emit-types` covers more of a typed signature.** A function with no
  parameters now gets its proven return type, and a parameter or return value
  proven to hold only Arrays of Numbers is annotated `number[]`.
