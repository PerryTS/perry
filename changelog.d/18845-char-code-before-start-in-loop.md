`s.charCodeAt(i - 1)` in a loop over `i < s.length` is NaN at `i = 0` again.
The program facts took every index at most `i` for an index of the string, so
the result was kept as an integer: `v !== v` was false and the value printed as
0. The same held for a local set to `i - 1` or counted down from `i`.
