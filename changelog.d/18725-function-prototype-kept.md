### Fixed
- A function whose prototype was set with `Object.setPrototypeOf(fn, obj)` keeps that prototype also when nothing else in the program holds `obj`. After enough allocation the function used to fall back to `Function.prototype`, and properties read through it became `undefined`. The prototype object and the function's internal key list are now also released together with the function.
