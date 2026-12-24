- **A constructor parameter shared with a closure.** When the new object never
  left its function, a parameter with a default value, or one that is assigned,
  read as `undefined` inside a closure of the constructor:
  `constructor(n = 1) { const m = () => n; this.e = m(); }`.
