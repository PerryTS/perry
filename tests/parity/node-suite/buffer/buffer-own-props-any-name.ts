// A byte container takes a property of any name.
const makers: Record<string, () => any> = {
  buffer: () => Buffer.from([1, 2, 3, 4]),
  slice: () => Buffer.from([0, 1, 2, 3, 4]).subarray(1),
  bytes: () => new Uint8Array([1, 2, 3, 4]),
  view: () => new Uint8Array(new Uint8Array([0, 0, 1, 2, 3, 4, 0, 0]).buffer, 2, 4),
  floats: () => new Float64Array([1, 2, 3, 4]),
  floatView: () => new Float64Array(new Float64Array([0, 1, 2, 3, 4]).buffer, 8, 4),
  arrayBuffer: () => new Uint8Array([1, 2, 3, 4]).buffer,
  dataView: () => new DataView(new Uint8Array([0, 1, 2, 3, 4]).buffer, 1),
};
const words = ['array-buffer', 'view-owner', 'pin-overflow', 'prototype'];
const names = words.flatMap((word) => [word, `#<perry:${word}>`, `\xff${word}`, `\ufffd${word}`]);
const values = [5, 1.2e-310, { a: 1 }];
const writes: Record<string, (o: any, name: string, value: unknown) => unknown> = {
  put: (o, name, value) => { o[name] = value; },
  json: (o, name, value) => Object.assign(o, JSON.parse(JSON.stringify({ [name]: value }))),
  define: (o, name, value) => Object.defineProperty(o, name, { value, writable: true, enumerable: true, configurable: true }),
  reflect: (o, name, value) => Reflect.set(o, name, value),
};

function churn() {
  let kept: object[] = [];
  for (let i = 0; i < 20000; i++) {
    kept.push({ i });
    if (kept.length > 500) kept = [];
  }
}

function state(o: any, plain: any): string {
  const elements = o instanceof ArrayBuffer ? new Uint8Array(o)
    : o instanceof DataView ? new Uint8Array(o.buffer, o.byteOffset, o.byteLength) : o;
  return [
    [...elements].join(''), o.length, o.byteLength,
    Object.getPrototypeOf(o) === Object.getPrototypeOf(plain),
    o instanceof ArrayBuffer || o.buffer instanceof ArrayBuffer,
    o.slice ? [...new Uint8Array(o.slice(1).buffer ?? o.slice(1))].length > 0 : '-',
    structuredClone(o).byteLength,
  ].join(' ');
}

for (const [kind, make] of Object.entries(makers)) {
  const plain = make();
  const expected = state(plain, plain);
  let same = 0, stored = 0, listed = 0, deleted = 0, total = 0;
  for (const name of names) {
    for (const [, write] of Object.entries(writes)) {
      for (const value of values) {
        for (const early of [true, false]) {
          total++;
          const o = make();
          if (!early) { void o.buffer; o.other = 1; }
          if (name in o || o[name] !== undefined || Object.hasOwn(o, name)) console.log('present before', kind, name);
          write(o, name, value);
          if (JSON.stringify(o[name]) === JSON.stringify(value)) stored++;
          if (Object.keys(o).includes(name) && Object.getOwnPropertyDescriptor(o, name)?.enumerable) listed++;
          if (state(o, plain) === expected) same++;
          if (delete o[name] && !(name in o) && state(o, plain) === expected) deleted++;
        }
      }
    }
  }
  churn();
  console.log(kind, expected, '|', same === total, stored === total, listed === total, deleted === total);
}

// A prototype of its own beside a property of the same word.
class Bytes extends Uint8Array { last() { return this[this.length - 1]; } }
for (const name of names) {
  const own: any = new Uint8Array([1, 2, 3]);
  Object.setPrototypeOf(own, Bytes.prototype);
  own[name] = null;
  if (own.last() !== 3 || Object.getPrototypeOf(own) !== Bytes.prototype) console.log('lost', name);
}
console.log('done');
