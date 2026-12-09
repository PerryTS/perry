A plain call made inside a constructor body no longer sees the enclosing
construction's `new.target`: `function f() { return new.target }` called from a
class or function constructor returns `undefined`, as does a method, a
generator or an async function called there. Each non-arrow body that reads
`new.target` binds it once at entry (`js_new_target_own`), and the Temporal
constructors, `trace_events` `Tracing`, `performance.timerify` wrappers and
N-API callbacks tell `[[Call]]` from `[[Construct]]` by the same one-shot
signal, so `Temporal.PlainDate()` inside a constructor throws again.
