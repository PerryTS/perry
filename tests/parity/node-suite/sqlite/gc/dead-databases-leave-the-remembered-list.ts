// parity-gc: verify
// A handle born by a constructor is a malloc object that names its prototype, so the write
// barrier may list it as a remembered parent. A full collection frees the dead ones: each must
// leave the list first, for the page pass that follows writes the header of every listed parent.
import { DatabaseSync } from "node:sqlite";

const kept: DatabaseSync[] = [];
let opened = 0;
for (let i = 0; i < 3000; i++) {
  const db = new DatabaseSync(":memory:");
  if (i % 300 === 0) kept.push(db);
  opened++;
}
let sum = 0;
kept.forEach((db, i) => (sum += (db.prepare(`select ${i} as v`).get() as { v: number }).v));
console.log("databases", opened, kept.length, sum);
