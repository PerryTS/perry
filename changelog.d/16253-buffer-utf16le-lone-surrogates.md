`Buffer#toString('utf16le')` (and `'ucs2'`) keeps an unpaired surrogate as that code unit instead of replacing it with U+FFFD, as Node does, so the decoded string is not well formed (#15735).

`Buffer.prototype` methods report the `length` Node does (`indexOf` 4, `toString` 3, `compare` 5, `readUIntLE` 2, ...) instead of 0.

`with`, `toReversed` and `toSorted` called on a `Buffer` return a `Uint8Array` (TypedArrayCreateSameType), as in Node, instead of a `Buffer` (#16110).
