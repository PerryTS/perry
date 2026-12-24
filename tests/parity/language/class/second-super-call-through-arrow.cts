var count = 0;
class A { constructor() { count += 1; } }
class B extends A { constructor() { super(); this.af = _ => super(); } }
var b = new B();
let ok = false;
try { b.af(); } catch (e) { ok = e instanceof ReferenceError; }
console.log(ok + ":" + count);
