- **Element updates use the held typed-array slots (R-TA-HOLD).** `x[k]++`,
  `x[k] op= v` and `x[k] = x[k] op v` of a typed array a loop holds read the
  held length and element base instead of the cell header, and `x[k]++` counts
  as a site of the hold. The proof is that of a held read or store: every call
  in the region is followed by the refresh, and a right operand that can run
  code re-derives the address from the refreshed slots.
  `PERRY_TA_HOLD_RMW=0` is the A/B arm.
