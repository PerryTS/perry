A local whose every value is a uint32 (`x >>> k`, a typed-array element, a
non-negative literal, a copy) now lives in an `i32` register read unsigned
when the whole-program facts prove its interval within [0, 2^32 - 1], and
`(a + b) >>> 0`, `(a - b) >>> 0` and longer sums over such values are one
wrapping integer add or subtract. In indexed typed-array loops a scalar written
only by `>>>` is carried as a uint32, compared unsigned, and sums whose exact
value stays below 2^53 are computed in integers. `s = (s + u[i]) >>> 0` over a
`Uint32Array` no longer converts through doubles every iteration.
`PERRY_U32_LANE=0` turns these off together with the rest of R-U32-LANE.
