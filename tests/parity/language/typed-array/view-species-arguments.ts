// `subarray` makes its result with the species of the receiver (ECMA-262
// 23.2.3.30, TypedArraySpeciesCreate). A species of the program receives the
// viewed ArrayBuffer, the byte offset and the new length, as `new K(buffer,
// offset, length)` does: never the view. An ArrayBuffer has no elements and
// no `buffer`, so both reads are `undefined`.
function tell(name: string, b: any, o: any, l: any) {
  const first = b[0];
  const again = b.buffer;
  console.log(name, first === undefined, again === undefined, b instanceof ArrayBuffer, o, l);
}

function own() {
  const a: any = new Uint8Array(8);
  for (let i = 0; i < 8; i++) a[i] = i + 1;
  const F: any = function (b: any, o: any, l: any) {
    tell("own", b, o, l);
    return new Uint8Array(b, o, l);
  };
  a.constructor = { [Symbol.species]: F };
  const s = a.subarray(2, 5);
  console.log(s.length, s[0], s.buffer === a.buffer);
}
own();

function same() {
  const a: any = new Float64Array(4);
  let got: any;
  a.constructor = { [Symbol.species]: function (b: any) { got = b; return new Float64Array(4); } };
  a.subarray(1);
  console.log(got === a, got === a.buffer, got.byteLength);
}
same();

class V extends Uint8Array {
  constructor(b: any, o?: any, l?: any) {
    super(b, o, l);
    if (typeof b !== "number") tell("class", b, o, l);
  }
}
const v = new V(6);
v[3] = 9;
const w = v.subarray(3);
console.log(w instanceof V, w.length, w[0]);

function chain() {
  const a = new Int16Array(4);
  const P: any = Int16Array.prototype;
  const C = P.constructor;
  P.constructor = {
    [Symbol.species]: function (b: any, o: any, l: any) {
      tell("chain", b, o, l);
      return new Int16Array(2);
    },
  };
  console.log(a.subarray(1, 3).length);
  P.constructor = C;
  console.log(a.subarray(1, 4).length);
}
chain();

function statics() {
  const a = new Uint32Array(4);
  a[2] = 7;
  const S = Symbol.species;
  Object.defineProperty(Uint32Array, S, {
    configurable: true,
    value: function (b: any, o: any, l: any) {
      tell("static", b, o, l);
      return new Uint32Array(b, o, l);
    },
  });
  const s = a.subarray(2);
  console.log(s.length, s[0]);
  delete (Uint32Array as any)[S];
  console.log(a.subarray(1).length);
}
statics();
