// parity-gc: stress
// An enabled hook keeps running although the program holds no reference to it;
// a disabled one stays off.
import { createHook } from "node:async_hooks";

let before = 0;
let off = 0;

function enableAndForget() {
  createHook({ before() { before++; } }).enable();
  createHook({ before() { off++; } }).enable().disable();
}

function churn() {
  const keep: unknown[] = [];
  for (let i = 0; i < 500; i++) keep.push({ i, text: "filler " + i });
  const g = (globalThis as any).gc;
  if (typeof g === "function") g();
  return keep.length;
}

enableAndForget();
churn();
setTimeout(() => {
  churn();
  const seen = before;
  setTimeout(() => {
    console.log("first", seen > 0, "later", before > seen, "off", off);
  }, 1);
}, 1);
