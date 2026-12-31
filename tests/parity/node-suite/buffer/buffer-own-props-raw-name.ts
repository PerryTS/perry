// Properties of byte objects whose names SQLite cast from bytes that are not UTF-8.
import { DatabaseSync } from 'node:sqlite';

const db = new DatabaseSync(':memory:');
const raw = (word: string): string =>
  (db.prepare(`SELECT CAST(x'ff${Buffer.from(word).toString('hex')}' AS TEXT) AS t`).get() as any).t;
const makers: Record<string, () => any> = {
  slice: () => Buffer.from([0, 1, 2, 3, 4]).subarray(1),
  bytes: () => new Uint8Array([1, 2, 3, 4]),
  view: () => new Uint8Array(new Uint8Array([0, 1, 2, 3, 4]).buffer, 1),
  arrayBuffer: () => new Uint8Array([1, 2, 3, 4]).buffer,
  dataView: () => new DataView(new Uint8Array([0, 1, 2, 3, 4]).buffer, 1),
};
for (const [kind, make] of Object.entries(makers)) {
  for (const word of ['array-buffer', 'view-owner', 'pin-overflow', 'prototype']) {
    const name = raw(word);
    let kept = 0;
    for (const value of [5, 1.2e-310, { a: 1 }]) {
      for (const early of [true, false]) {
        const o = make();
        if (!early) { void o.buffer; o.other = 1; }
        if (o[name] !== undefined || name in o) console.log('present before', kind, word);
        o[name] = value;
        Reflect.set(o, name, value);
        delete o[name];
        const bytes = ArrayBuffer.isView(o) ? new Uint8Array(o.buffer, o.byteOffset, o.byteLength) : new Uint8Array(o);
        if ([...bytes].join() === '1,2,3,4' && o.byteLength === 4
          && Object.getPrototypeOf(o) === Object.getPrototypeOf(make())
          && structuredClone(o).byteLength >= 4) kept++;
      }
    }
    console.log(kind, word, kept);
  }
}
