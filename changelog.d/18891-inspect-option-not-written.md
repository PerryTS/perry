`util.inspect` and `console.dir` no longer read an option as `true` when the program assigns it only in a branch that
did not run (`const o = {}; if (cond) o.colors = true; inspect(v, o)`).
