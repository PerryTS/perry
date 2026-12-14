- **Error `cause` follow-ups.** An Error subclass that passes `options` to
  `super(message, options)` (or relies on the default derived constructor)
  runs HasProperty before reading `cause` and installs an own `cause` even
  when its value is `undefined` (#16248). `new Error(m, { … })` takes the
  compile-time cause only from a literal whose one property is `cause`, so a
  later spread or another property follows InstallErrorCause at run time.
  `key in err` on an Error whose prototype is a Proxy asks the proxy's `has`
  trap. `Promise.all`/`any`/`race`/`allSettled` and `AggregateError` step an
  array's own `[Symbol.iterator]` instead of cloning the array.
