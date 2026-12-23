- **A constructor that makes a temporary of its own class.** The compiler
  overflowed its stack on `class D { constructor(v) { const t = new D(..); .. } }`
  when the temporary did not leave the constructor. A closure in the
  constructor that made one (`this.next = () => { const t = new D(d + 1); .. }`)
  gave it the outer `d`.
  A subclass without a constructor of its own, made in such a closure, got the
  outer values too, also when the object left the closure.
