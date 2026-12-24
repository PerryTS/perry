// Regression test for #5437 (Next.js Wall #6, p-queue `PQueue` undefined `.default` capture): a
// class EXPRESSION that EXTENDS a captured local and reads a property off ANOTHER captured local in
// its constructor — assigned to a member (`c.default = class extends Base { … dep.default … }`) and ...
"use strict";
// Faithful to Next.js's bundled p-queue: a nested IIFE "webpack module" with
// module-scope `let` bindings assigned from an inner require, then a class
// EXPRESSION assigned to `c.default` that EXTENDS a captured `Base` and reads
// `.default` off a captured `dep` in its constructor.
const pqMod = (() => {
  let Base, dep;
  var inner = {
    993: (m) => { m.exports = class { ping() { return "base"; } }; },
    821: (m) => { m.exports = { default: "DEP_DEFAULT" }; },
  };
  const cache = {};
  function req(id) {
    if (cache[id]) return cache[id].exports;
    const m = (cache[id] = { exports: {} });
    inner[id](m);
    return m.exports;
  }
  Base = req(993);
  dep = req(821);
  const c = {};
  Object.defineProperty(c, "__esModule", { value: true });
  c.default = class extends Base {
    constructor(opts) {
      super();
      this.q = Object.assign({ queueClass: dep.default }, opts).queueClass;
    }
    who() { return this.q; }
  };
  return c;
})();

// webpack interop default-getter (`__webpack_require__.n`): returns a function
// that yields module.default.
function interopDefault(mod) {
  return mod && mod.__esModule ? () => mod.default : () => mod;
}
const tH = interopDefault(pqMod);

// Another class that constructs the captured class from INSIDE its ctor, via
// the runtime dynamic-construct path `new (tH())()` (class name not static).
class Consumer {
  constructor() {
    this.cb = new (tH())();
  }
  result() {
    return this.cb.who() + "|" + this.cb.ping();
  }
}
const inst = new Consumer();
console.log("r=" + inst.result());
