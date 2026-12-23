- **A typed-array hold stays open over a loop whose calls stand in a branch
  (R-TA-HOLD-COND).** A loop with a call was never a hold region, so every
  access outside its inner loops decoded the cell header and every inner loop
  computed its holds again at each entry. A loop whose calls all stand in the
  arm of an `if` or a `switch` case is now a region when one trip can save more
  instructions than the refreshes after its calls cost; each call is followed
  by the refresh, as in every other region. `PERRY_TA_HOLD_COND=0` is the A/B
  arm.
