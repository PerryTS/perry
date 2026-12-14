GC: a copying minor scans an array's slots with one straight loop (R-SLOT-LOOP),
as it already scans an ordinary object's. The array's `named` edge, its dense
element prefix (unless the layout state is pointer-free) and its key-attributes
word go straight to the slot visit, in the generic walk's order, with the
parent's weak and remembering facts decided once per array. The per-element
visitor closure, its lazy facts and the before/after re-read for a rewrite hook
the Array type does not have are gone. Test and debug builds check every
scanned array's slot list against the generic walk.
On gchostile `fragment` this cuts 1.74e9 of 77.61e9 instructions (-2.2%) with
the same peak RSS.
