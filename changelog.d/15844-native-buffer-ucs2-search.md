`Buffer#indexOf`, `#lastIndexOf` and `#includes` with a UTF-16LE encoding search
by 2-byte code unit, for a string and for a Buffer or `Uint8Array` needle, with
Node's offset rounding. They searched by byte and dropped a view needle's
encoding.
