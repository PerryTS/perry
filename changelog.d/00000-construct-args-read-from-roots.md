`Date.UTC(...)`, `new Date(y, m, ...)`, `Reflect.construct` of a class or a
class expression with a `Proxy` newTarget, and `new Error(msg, { cause })` read
every argument where it is after a garbage collection that an earlier
argument's conversion (or the instance's allocation) ran; they crashed or used
a stale value before. A `Proxy` called as a function and a static method with a
rest parameter copy their arguments after the array allocation the same way.
`performance.mark`, `performance.measure`, `new PerformanceMark` and the other
`perf_hooks` calls that take an options object read each option from the object
where it is after the option key's allocation.
