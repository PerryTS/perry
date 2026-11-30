- **Inherited reads on Web constructors.** `CustomEvent.__proto__ === Event`
  and `CustomEvent.AT_TARGET` (and the same reads on `MessageEvent`, `File`,
  `BroadcastChannel`, ...) are right before anything else touched the family,
  and a function whose [[Prototype]] is another function answers `__proto__`
  with its own parent.
