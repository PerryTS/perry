- **`%TypedArray%.prototype.toString` is `Array.prototype.toString` from 
  the start.** It was missing from the typed-array prototype until Array was 
  first used, which changed its own-key order and identity.
