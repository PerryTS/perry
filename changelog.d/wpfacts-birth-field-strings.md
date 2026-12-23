- **Whole-program analysis keeps string literals in object fields across
  summarized calls.** A factory returning an object with a conditional
  spread could turn a constant field into any string in each caller. The
  solver now copies the field's initial string set into the new object.
