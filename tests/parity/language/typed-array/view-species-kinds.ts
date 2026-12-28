// `subarray` makes its result with the species of the receiver (ECMA-262
// 23.2.3.30, TypedArraySpeciesCreate). Whatever kind of value the species is,
// it receives the viewed ArrayBuffer first, never the view: an ArrayBuffer
// has no elements, so each element read is `undefined`.

function bound() {
  const a: any = new Uint8Array(8);
  for (let i = 0; i < 8; i++) a[i] = i + 1;
  const F: any = function (this: any, tag: any, b: any, o: any, l: any) {
    let u = 0;
    for (let i = 0; i < 8; i++) {
      const v: any = b[i];
      if (v === undefined) u++;
    }
    console.log("bound", b[0], u, b instanceof ArrayBuffer, o, l);
    return new Uint8Array(b, o, l);
  };
  const C: any = { [Symbol.species]: F.bind(null, "x") };
  a.constructor = C;
  const s = a.subarray(2, 5);
  console.log(s.length, s[0]);
}
bound();

function proxy() {
  const a: any = new Uint8Array(8);
  for (let i = 0; i < 8; i++) a[i] = i + 1;
  const F: any = function (b: any, o: any, l: any) {
    let u = 0;
    for (let i = 0; i < 8; i++) {
      const v: any = b[i];
      if (v === undefined) u++;
    }
    console.log("proxy", b[0], u, b instanceof ArrayBuffer, o, l);
    return new Uint8Array(b, o, l);
  };
  const C: any = { [Symbol.species]: new Proxy(F, {}) };
  a.constructor = C;
  const s = a.subarray(2, 5);
  console.log(s.length, s[0]);
}
proxy();

function subclass() {
  const a: any = new Uint8Array(8);
  for (let i = 0; i < 8; i++) a[i] = i + 1;
  class C extends Uint8Array {
    constructor(b: any, o: any, l: any) {
      super(b, o, l);
      let u = 0;
      for (let i = 0; i < 8; i++) {
        const v: any = b[i];
        if (v === undefined) u++;
      }
      console.log("subclass", b[0], u, b instanceof ArrayBuffer, o, l);
    }
  }
  a.constructor = C;
  const s = a.subarray(2, 5);
  console.log(s.length, s[0]);
}
subclass();

function getter() {
  const a: any = new Uint8Array(8);
  for (let i = 0; i < 8; i++) a[i] = i + 1;
  class C {
    static get [Symbol.species](): any {
      return function (b: any, o: any, l: any) {
        let u = 0;
        for (let i = 0; i < 8; i++) {
          const v: any = b[i];
          if (v === undefined) u++;
        }
        console.log("getter", b[0], u, b instanceof ArrayBuffer, o, l);
        return new Uint8Array(b, o, l);
      };
    }
  }
  a.constructor = C;
  const s = a.subarray(2, 5);
  console.log(s.length, s[0]);
}
getter();

class V extends Uint8Array {
  constructor(b: any, o?: any, l?: any) {
    super(b, o, l);
    if (typeof b === "number") return;
    let u = 0;
    for (let i = 0; i < 4; i++) {
      const v: any = b[i];
      if (v === undefined) u++;
    }
    console.log("receiver", b[0], u, b instanceof ArrayBuffer, o, l);
  }
}
class W extends V {}
const v = new W(6);
v[3] = 9;
const w = v.subarray(3);
console.log(w instanceof W, w.length, w[0]);
