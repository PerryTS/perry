- **GC: a pointer field logged as eight bytes on wasm32 lost its referent in an
  incremental mark.** The SATB pre-store logs the word a store is about to
  overwrite as a `u64`. For a field that holds a machine pointer (an array's
  `named` property bag, a closure's `props`, an object's `meta`, a promise's
  callback context, a buffer's `link`, a regex cell's `dfa` and `perex_program`)
  the field is four bytes on ILP32 and the four bytes after it are padding that
  nothing writes, so the log carried whatever the nursery held there as the high
  half. The drain rejects such a word as out of range, the edge was never
  shaded, and growing an old array that owned a property bag while an
  incremental full marked left the bag to be swept while the new array still
  named it. The pre-store now reads a pointer field as a pointer
  (`satb_pre_store_ptr`).
- **GC: a promise's reaction slots and the other pointer fields stored through
  the word-slot helper were read and written as eight bytes on wasm32.**
  `on_fulfilled`, `on_rejected` and `next` are adjacent four-byte pointers on
  ILP32, and `runtime_store_resolved_gc_heap_word_slot` read and wrote a `u64`
  at each. Settling an awaited promise clears them after the step closure is
  queued; during an old-generation mark the pre-store log held the neighbouring
  slot as the high half, the drain rejected it, the closure was never shaded,
  and the parked async frame (its locals live in boxes the closure holds) was
  swept while still queued and woke up over freed memory (Storage hashing an
  upload died with `hash.digest is not a function`). Each such store also zeroed
  the field after the slot. Pointer-width fields (a promise's reaction slots, an
  Error's `stack`, `errors` and `frames`, a symbol's `description`, a Set's or
  Map's `store`, a proxy's `props`) now go through `runtime_store_gc_ptr_slot`
  and `runtime_store_resolved_gc_ptr_slot`, which move one machine word.
