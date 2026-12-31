An iterator of a `Set` or a `Map` that is held while the collection is cleared
twice or more goes on with the entries added afterwards. It could skip them, and
a `for...of` loop could end early.
