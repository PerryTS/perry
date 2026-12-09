Keyed (`o[1]()`), own non-callable (`o.n()` with `o.n = 5`), builtin-name (`o.push(1)` on a plain object) and array method calls name the callee in their TypeError as Node does.
