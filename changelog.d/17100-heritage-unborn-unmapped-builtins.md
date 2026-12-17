- **Subclassing `URLSearchParams`, `FormData`, `TextEncoder`, `TextDecoder`,
  `AbortController` and `Response`.** A top-level `class C extends
  URLSearchParams {}` defined before the program touched the global object
  threw `TypeError: Super constructor is not a constructor` on `new C()`, with
  an implicit constructor or an explicit `super(...)`. The definition took the
  shortcut that skips reading the global, but these families have no reserved
  class id, so the class was left without a parent. `Response`'s reserved id
  resolves to `WeakSet`, so a `Response` subclass inherited from `WeakSet`
  (`WeakSet.prototype.add is not a function`). The shortcut now applies only
  to families whose reserved id resolves back to them; the rest read the
  global as before.
