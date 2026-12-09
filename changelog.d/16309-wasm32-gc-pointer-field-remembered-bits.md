- **wasm32: young values hung off an old object's pointer field.** On a
  32-bit target, storing a fresh object into an old object's four-byte
  pointer field (its meta record for computed-key and global properties, a
  closure's property bag, a class expression's statics, a Map's entry store)
  set a bit in the slot remembered bitmap, which the minor collector reads as
  an eight-byte JS value. The child was neither forwarded nor kept alive, so
  the property later read as `undefined` or the program trapped (#16290).
  Those stores now take the (page, owner) remembered entry, whose scan walks
  the owner's descriptor at each field's width. 64-bit targets are unchanged.
