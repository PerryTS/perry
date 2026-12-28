**hir: an anonymous function that is the default of an assignment pattern takes the name of its target.** After `[a = () => 1] = []` or `({ k: a = () => 1 } = {})`, `a.name` is `"a"`, as in a declaration. The same holds for function expressions and classes. A member target, a parenthesized target and a named function are unaffected.

A class that is the default of a destructuring pattern no longer decides what `new`, a static member or a call on the target uses: after `const { C = class {} } = { C: Other }`, `new C()` constructs `Other`.
