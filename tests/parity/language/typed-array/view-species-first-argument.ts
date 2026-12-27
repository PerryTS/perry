// `subarray` makes its result with the species of the receiver (ECMA-262
// 23.2.3.30, TypedArraySpeciesCreate). A species of the program receives the
// viewed ArrayBuffer first, never the view: an ArrayBuffer has no elements,
// so each element read is `undefined`.
function count(b: any): number {
  let u = 0;
  for (let i = 0; i < 4; i++) {
    const v: any = b[i];
    if (v === undefined) u++;
  }
  return u;
}

function own() {
  const a: any = new Uint8Array(8);
  for (let i = 0; i < 8; i++) a[i] = i + 1;
  a.constructor = {
    [Symbol.species]: function (b: any, o: any, l: any) {
      let u = 0;
      for (let i = 0; i < 8; i++) {
        const v: any = b[i];
        if (v === undefined) u++;
      }
      console.log("own", b[0], u, b instanceof ArrayBuffer, o, l);
      return new Uint8Array(b, o, l);
    },
  };
  const s = a.subarray(2, 5);
  console.log(s.length, s[0]);
}
own();

function statics() {
  const a = new Uint32Array(4);
  a[2] = 7;
  Object.defineProperty(Uint32Array, Symbol.species, {
    configurable: true,
    value: function (b: any, o: any, l: any) {
      console.log("static", b[0], count(b), b instanceof ArrayBuffer, o, l);
      return new Uint32Array(b, o, l);
    },
  });
  const s = a.subarray(2);
  console.log(s.length, s[0]);
}
statics();
