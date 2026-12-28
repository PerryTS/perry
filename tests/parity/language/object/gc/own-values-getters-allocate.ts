// parity-env: PERRY_GC_FORCE_EVACUATE=1 PERRY_GC_VERIFY_EVACUATION=1 PERRY_GC_PROTECT_FROMSPACE=1
// Object.values and Object.entries, a Proxy's [[Set]], Array.from of an
// array-like and a JSON.parse reviver run code that allocates between keys.
const make = (n: number): any => {
  let t: any[] = [];
  for (let i = 0; i < 60; i++) t = [t.length, { i }, "s" + i + "_long_text"];
  return { n, tag: "v" + n + "_heap_string", t: t.length };
};
const add = (o: any): any => {
  for (let i = 0; i < 5; i++) {
    Object.defineProperty(o, "getter_key_" + i, {
      get() { return make(i); },
      enumerable: true,
      configurable: true,
    });
  }
  o["plain_" + make(9).n] = make(8);
  return o;
};
const receivers: Record<string, () => any> = {
  object: () => ({}),
  func: () => function () {},
  string: () => new String("abc"),
  uint8: () => new Uint8Array(2),
  uint16: () => new Uint16Array(2),
  buffer: () => Buffer.from("ab"),
  proxy: () => new Proxy({ first: make(1) } as any, {
    get(t, k) { make(2); return Reflect.get(t, k); },
    getOwnPropertyDescriptor(t, k) { make(3); return Reflect.getOwnPropertyDescriptor(t, k); },
  }),
};
for (const kind in receivers) {
  const o = add(receivers[kind]());
  for (let round = 0; round < 2; round++) {
    console.log(kind, JSON.stringify(Object.entries(o)));
    console.log(kind, JSON.stringify(Object.values(o)));
  }
}

const like: any = { length: 6 };
for (let i = 0; i < 6; i++) Object.defineProperty(like, i, { get() { return make(i); } });
console.log(JSON.stringify(Array.from(like)));
console.log(JSON.stringify(Array.from(like, (v: any) => [v, make(1)])));

const text = JSON.stringify({ a: [make(1), make(2), "text_string_long"], b: { c: make(3), d: null } });
console.log(JSON.stringify(JSON.parse(text, (_, v) => {
  make(1);
  return typeof v === "number" ? make(v) : v;
})));
console.log(JSON.stringify(JSON.parse(text, (_, v, context?: any) => {
  make(2);
  return context?.source ? context.source + "_source" : v;
})));
