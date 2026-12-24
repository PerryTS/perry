A type assertion or parentheses around the callee of an optional call keep its receiver: `(o.m as F)?.(x)` and `(super.m as F)?.(x)` call `m` with `this` = `o` and the current `this`.
