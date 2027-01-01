The result of `RegExp.prototype.exec`, `match` and `matchAll` is filled with less work: a text is copied at once and not byte by byte, and the array is born ready for values of any kind.
