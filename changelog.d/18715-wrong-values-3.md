Each evaluation of a class expression owns its static accessors. A static getter or setter taken from a descriptor, one with a Symbol or computed key, and `Reflect.get` or `Reflect.set` between two evaluations run in the evaluation they were taken from, a deleted accessor is gone from that evaluation only, and `Object.getOwnPropertyNames` lists it.

A `var` of a function body that has the name of a parameter is its own variable when a closure in the parameter list reads that name: `(a, f = () => a) => { var a; … }`.

A write to `message`, `cause` or `stack` of a sealed or non-extensible Error is kept, and `Object.defineProperty(error, "message", { writable: false })` keeps the value. Spread and `Object.assign` of a sparse array copy its own keys, where an array holding index 4294967294 never finished. `ArrayBuffer.prototype.slice` and `subarray` measure with the length read before their index conversions, so a `valueOf` that resizes the buffer gives Node's result.
