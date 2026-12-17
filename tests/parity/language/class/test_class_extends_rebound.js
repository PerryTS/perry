// The binding is read at the class definition, including on the first call.
class Top { hi() { return "P"; } }
Top = class Top2 { hi() { return "P2"; } };
class Child extends Top {}
console.log(new Child().hi());

function local() {
  class P { hi() { return "P"; } }
  P = class P2 { hi() { return "P2"; } };
  class K extends P {}
  return new K().hi();
}
console.log(local());

function factory(replace) {
  class P { hi() { return "P"; } }
  if (replace) P = class P2 { hi() { return "P2"; } };
  const expected = P;
  class K extends P {}
  const E = class extends P {};
  P = class Later { hi() { return "later"; } };
  return [new K().hi(), new E().hi(), Object.getPrototypeOf(K) === expected];
}
console.log(JSON.stringify(factory(true)), JSON.stringify(factory(false)));

var once = (cb, mod) => () =>
  (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);
var simple = once(function (exports) {
  class P { hi() { return "P"; } }
  P = class P2 { hi() { return "P2"; } };
  class K extends P {}
  exports.r = new K().hi();
});
console.log(simple().r);

var captured = once(function (exports) {
  class P { hi() { return "P"; } }
  let x = "s";
  x = 2;
  P = class P2 { hi() { return "P2"; } };
  class K extends P {
    static mk() { return new K(); }
    static sx() { return x; }
    get x() { return x; }
  }
  x = 4;
  exports.r = [K.mk().hi(), K.mk().x, K.sx(), K.mk() instanceof K];
});
console.log(JSON.stringify(captured().r));

function id(v) { return v; }
var derived = once(function (exports) {
  class P { hi() { return "P"; } }
  let x = "s";
  x = 2;
  const P0 = P;
  P = class extends P0 {};
  id(x = { o: 1 });
  class K extends P {
    static mk() { return new K(); }
    static sx() { return typeof x; }
    static self() { return K; }
    get x() { return typeof x; }
  }
  exports.r = [K.mk().hi(), K.mk().x, K.sx(), K.mk() instanceof K, K.self() === K, new (K.self())().x];
});
console.log(JSON.stringify(derived().r));

var x;
var minimal = once(function (exports) {
  class P { hi() { return "P"; } }
  P = class P2 { hi() { return "P2"; } };
  class K extends P {
    static mk() { return new K(); }
    static sx() { return x; }
  }
  x = 4;
  exports.r = [K.mk().hi(), K.mk().x, K.sx(), K.mk() instanceof K];
});
console.log(JSON.stringify(minimal().r));

function change() { Earlier = class Changed { hi() { return "changed"; } }; }
class Earlier { hi() { return "initial"; } }
change();
class Later extends Earlier {}
console.log(new Later().hi());

export {};
