Code made at run time (`new Function`, `eval`) runs as Node 26.12.1 runs it.
Classes with `super()`, fields, accessors and private members, computed names,
getters and setters in literals, `new.target` and spread of `arguments` work;
each turn of `for (let i ...)` has its own `i`; and invalid code throws the
early `SyntaxError` it was missing. The compiler judges constant texts by the
same rules.
