Numeric array loops no longer write past a frozen, shortened or refilled array when an operand is an object whose `valueOf`, `toString` or `Symbol.toPrimitive` changes the array: the fast loop copy is made only when every converted operand is proven to be a primitive.

A run of masked table reads (`t[k & 7] ^ t[(k + 1) & 7] ...`) no longer returns wrong values when a statement between the reads stores an object into a typed array (`out[1] = o`) and the object's `valueOf` changes the table.
