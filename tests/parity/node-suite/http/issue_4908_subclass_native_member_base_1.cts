// Regression test for #4908: subclassing a native member base whose trailing property name equals
// the subclass's OWN name — the canonical node:http shape `class Agent extends http.Agent { ... }`
// — OOM-crashed codegen.
// The exact failing shape: `class Agent extends http.Agent` (name collision with the `Agent`
// property), an overriding method that calls `super.createConnection(...)`, and a captured
// module-level `let` mutated via `++`. Pre-fix this OOM-looped codegen; it must now compile and ...
const http = require('http');
let socketsCreated = 0;

class Agent extends http.Agent {
  createConnection(options: any, oncreate: any) {
    socketsCreated++;
    return super.createConnection(options, oncreate);
  }
}

const a = new Agent();
console.log('ctor-ok', typeof a === 'object');
console.log('method-ok', typeof a.createConnection === 'function');
console.log('captured-let', socketsCreated);
