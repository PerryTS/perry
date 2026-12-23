fix(realm): `Worker.prototype[Symbol.asyncDispose]` and `URLPattern.prototype[Symbol.toStringTag]` are declared

A branch on either was compiled as never taken. The check that compares the declared prototypes with the live ones now also compares their well-known symbol keys, as it does the string keys.
