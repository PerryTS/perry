// A user subclass of a built-in Error inherits that Error's prototype and constructor,
// and its instances are Error objects (#15935).
class E0 extends Error {}
class ECtor extends TypeError { constructor(m: string) { super(m + "!"); } }
class ESub extends E0 { tag() { return "sub"; } }
class EEmpty extends RangeError {}

const e0: any = new E0("a");
const p1 = Object.getPrototypeOf(e0);
console.log(p1 === E0.prototype, Object.getPrototypeOf(p1) === Error.prototype, Object.getPrototypeOf(E0) === Error);
console.log(e0.name, String(e0), `${e0}`, Object.prototype.toString.call(e0));

const ec: any = new ECtor("t");
console.log(String(ec), ec.name, ec instanceof TypeError, ec instanceof Error, Object.getPrototypeOf(ECtor) === TypeError);

const es: any = new ESub("s");
console.log(String(es), es.tag(), es instanceof E0, Object.getPrototypeOf(ESub.prototype) === E0.prototype);

const ee: any = new EEmpty();
console.log(String(ee), ee.message === "", Object.prototype.hasOwnProperty.call(ee, "message"));

try {
  throw new ECtor("thrown");
} catch (x: any) {
  console.log(x.name, x.message, x instanceof ECtor, String(x));
}

function local() {
  class LocalErr extends SyntaxError {}
  const le: any = new LocalErr("loc");
  console.log(Object.getPrototypeOf(LocalErr) === SyntaxError, le.name, String(le), Object.prototype.toString.call(le), le instanceof LocalErr);
}
local();
