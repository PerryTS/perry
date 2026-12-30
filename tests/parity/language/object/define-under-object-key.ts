// A define converts its key (ECMA-262 7.1.19 ToPropertyKey): under an object
// that inherits Object.prototype.toString it creates "[object Object]"
// (20.1.2.4 Object.defineProperty step 2, B.2.2.2 / B.2.2.3 step 3).
class Key { constructor() { (this as any).z = 1; } }
class Holder { constructor() { (this as any).a = 1; } }
const more = process.argv.length > 40;
const TAG = "[object Object]";
const show = (label: string, v: any) => console.log(label, typeof v, String(v));

// The key is a String or an object: a data property, a getter, a value call.
const made: any = new Key();
const either: any = more ? "a" : made;
const n1: any = new Holder();
Object.defineProperty(n1, either, { value: "data" });
show("data", n1[TAG]);
show("data a", n1.a);
const n2: any = new Holder();
n2.__defineGetter__(either, () => "getter");
show("getter", n2[TAG]);
show("getter a", n2.a);
const n3: any = new Holder();
const define: any = [Object.defineProperty, Reflect.defineProperty][more ? 1 : 0];
define(n3, either, { value: "called" });
show("called", n3[TAG]);
show("called a", n3.a);

// The conversion of the key changes between two defines.
const n4: any = new Holder();
const k4: any = new Key();
const under = (k: any) => n4.__defineGetter__(k, () => "got");
under(k4);
show("before", n4.a);
k4.toString = () => "a";
under(k4);
show("after", n4.a);
show("after", n4[TAG]);

// A reject function as key: its NativeFunction text (20.2.3.5).
const n5: any = new Holder();
new Promise((_res: any, rej: any) => {
  n5.__defineGetter__(rej, () => "settle");
  show("settle", n5[String(rej)]);
  show("settle a", n5.a);
  rej.toString = () => "a";
  n5.__defineGetter__(rej, () => "own text");
  show("own text", n5.a);
}).catch(() => {});

// Without a callable the call throws and defines nothing (step 2).
const n6: any = new Holder();
for (const f of [5, {}, () => "third"] as any[]) {
  try {
    n6.__defineGetter__(new Key(), f);
    console.log("defined");
  } catch (e) {
    console.log(e instanceof TypeError);
  }
  show("callable", n6[TAG]);
}
