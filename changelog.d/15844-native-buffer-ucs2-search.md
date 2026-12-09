`Buffer#indexOf`, `#lastIndexOf` and `#includes` with a UTF-16LE encoding search
by 2-byte code unit, for a string and for a Buffer or `Uint8Array` needle, with
Node's offset rounding. They searched by byte and dropped a view needle's
encoding.

A negative number needle searches for its low byte, as in Node, instead of
matching nothing or crashing. A plain `Uint8Array` searches by element: an
extra argument is no encoding, and only an integral number in 0..=255 matches.
