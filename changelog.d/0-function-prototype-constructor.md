- A call through the `constructor` of a function's prototype object
  (`new P.prototype.constructor(1)`, `new instance.constructor(1)`) is no longer
  taken for one that never runs, which could print a wrong value: the solver now
  states `constructor` on the prototype object every such function is made with.
