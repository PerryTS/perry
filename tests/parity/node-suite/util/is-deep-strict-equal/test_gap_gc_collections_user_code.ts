// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=17625 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// #17625: comparing two members of a Map or Set can run user code that
// collects. The members after them still compare.
import * as util from "node:util";
import assert from "node:assert";

function churn(): number {
  const kept: any[] = [];
  for (let i = 0; i < 40; i++) kept.push({ i, s: "k" + i });
  return kept.length;
}
// The value is behind a getter; the hook must not stand for the object.
const member = (v: any): any => {
  const hook = util.inspect.custom;
  return Object.defineProperty({ get v() { churn(); return v; } }, hook, {
    value: () => "hooked " + churn(),
    enumerable: false,
  });
};
const eq = util.isDeepStrictEqual;

const map = (last: any) =>
  new Map<any, any>([[member(1), member("a" + 1)], [{ k: 2 }, member(2)], [member(3), { v: "x" + last }]]);
const set = (last: any) => new Set<any>([member("a" + 1), { k: 2 }, member({ deep: last }), "s" + 1]);

for (let round = 0; round < 2; round++) {
  console.log("map", eq(map(1), map(1)), eq(map(1), map(2)));
  console.log("set", eq(set(1), set(1)), eq(set(1), set(2)));
  console.log("nested", eq(new Map([["m", set(1)]]), new Map([["m", set(1)]])), eq(new Set([map(1)]), new Set([map(2)])));
  console.log("object", eq([member(1), { after: "x" + 1 }], [member(1), { after: "x" + 1 }]), eq(member(1), member(2)));
  assert.deepStrictEqual(map(1), map(1));
  assert.notDeepStrictEqual(set(1), set(2));
  assert.partialDeepStrictEqual(
    { list: [member(1), { k: member(2) }], tail: "x" + 1, extra: 1 },
    { list: [member(1), { k: member(2) }], tail: "x" + 1 },
  );
  try {
    assert.deepStrictEqual(map(1), map(2));
  } catch (e: any) {
    console.log("thrown", e.code, e.actual instanceof Map, e.expected.size, [...e.expected.values()][2].v);
  }
  try {
    assert.notDeepStrictEqual(set(1), set(1));
  } catch (e: any) {
    console.log("thrown", e.code, e.actual.has("s" + 1), e.expected.size);
  }
  console.log("depth", eq({ a: { b: { c: { d: 1 } } } }, { a: { b: { c: { d: 2 } } } }));
  console.log("order", eq({ a: 1, b: 2 }, { b: 2, a: 1 }));
}
