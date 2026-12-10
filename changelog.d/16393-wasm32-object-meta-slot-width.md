- **wasm32: object meta read at the wrong offset.** Five codegen sites (the
  for-in table check and read, the layout store's meta arm, and two
  proto-constant paths) loaded an i64 at `slot_base - 8`, which on wasm32 is
  the header's padding word plus the 4-byte meta pointer. They now use the
  target's meta offset and pointer width.
