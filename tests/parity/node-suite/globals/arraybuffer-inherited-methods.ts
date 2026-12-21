// Methods an ArrayBuffer, SharedArrayBuffer or DataView inherits from
// Object.prototype (ECMA-262 20.1.3): they use no argument, `toLocaleString`
// invokes the receiver's own `toString`.
class P {
  v = 7;
}
const never = () => {
  console.log("never");
};
const bufs: any[] = [new ArrayBuffer(8), new SharedArrayBuffer(8), new DataView(new ArrayBuffer(8))];
for (const b of bufs) {
  console.log(b.toLocaleString(never), b.toString(never), b.valueOf(never) === b);
  console.log(b.hasOwnProperty("tag"), b.propertyIsEnumerable("byteLength"));
  try {
    b.then(never);
  } catch (e) {
    console.log(e instanceof TypeError);
  }
}
const one: any = new ArrayBuffer(8);
const same: any = one.valueOf(never);
same.tag = new P();
console.log(one.tag.v, same.tag.v, same.byteLength);
one.toString = function (this: any) {
  return "own " + this.byteLength + " " + arguments.length;
};
console.log(one.toLocaleString(never));
class Q {
  w = 3;
  go() {
    return this.w;
  }
}
const own: any = new ArrayBuffer(4);
let hit = new Q();
own.toString = function () {
  hit = new Q();
  hit.w = 5;
  return "s";
};
console.log(own.toLocaleString(never), hit.go());
