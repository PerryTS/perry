Explicit zero-argument `toString()` calls on dynamic receivers preserve the return value of a user-defined method, including a method copied by `for...in` or `Object.keys`. Numeric results remain numbers in arithmetic and in builds with `PERRY_VERIFY_FACTS=1`.
The method path also rejects a detached class constructor with no inherited `toString` and a non-callable override.
