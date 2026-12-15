// A class binding rebound before a later class extends it:
// `class P {}; P = class P2 {}; class K extends P {}`. K's [[Prototype]] is
// what the binding holds at K's definition (P2), so `new K()` runs P2's
// constructor and K's instances inherit P2's methods. The compiler linked K
// to P by name and declared P2's constructor a body that never runs
// (PERRY_VERIFY_FACTS=1: "inactive body", exit 86).
var once = (cb: any, mod?: any) => () =>
  (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);

const log: string[] = [];

var implicitCtor = once((exports: any) => {
  class P { hi() { return "P"; } }
  (P as any) = class P2 { hi() { return "P2"; } };
  class K extends P {
    static mk(): any { return new K(); }
  }
  exports.r = [K.mk().hi(), K.mk() instanceof K, Object.getPrototypeOf(K).name];
});

var explicitSuper = once((exports: any) => {
  class P { constructor() { log.push("P ctor"); } }
  (P as any) = class P2 {
    tag: string;
    constructor() { log.push("P2 ctor"); this.tag = "P2"; }
  };
  class K extends P {
    constructor() { super(); log.push("K ctor"); }
  }
  exports.r = (new K() as any).tag;
});

var rebasedOnParent = once((exports: any) => {
  class P0 { constructor() { log.push("P0 ctor"); } who() { return "P0"; } }
  class P { constructor() { log.push("P ctor"); } who() { return "P"; } }
  (P as any) = class extends P0 { constructor() { super(); log.push("rebound ctor"); } };
  class K extends P {}
  exports.r = new K().who();
});

console.log(JSON.stringify(implicitCtor().r));
console.log(explicitSuper().r);
console.log(rebasedOnParent().r);
console.log(log.join(","));
