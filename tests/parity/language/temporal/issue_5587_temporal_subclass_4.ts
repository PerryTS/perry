// Regression test for #5587: subclassing a `Temporal.<Type>` constructor must produce an instance
// that carries the Temporal brand, so the inherited prototype methods / accessor getters dispatch
// and `instanceof` resolves.
function check(construct: any, constructArgs: any[]) {
  let called = 0;
  class MySubclass extends construct {
    constructor() {
      super(...constructArgs);
      ++called;  // mutates AFTER super() — exercises Bug 1a stash placement
    }
  }
  new MySubclass();
  return called;
}

// Called at module level → inlined into module-init (Bug 1b: alpha-renamed ids)
console.log("duration called:", check(Temporal.Duration, [0, 0, 0, -4]));   // 1
console.log("plain-date called:", check(Temporal.PlainDate, [2021, 7, 20])); // 1
