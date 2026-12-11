// Rule R-B1-CONV, its watch, positive side: the program defines valueOf /
// toString / @@toPrimitive on its own objects and classes, never on the
// ArrayBuffer of `plane`. A numeric operator on `plane["buffer"]` then runs
// only the realm ToPrimitive on the buffer; the other operand valueOf runs on
// that operand. The array stays untouched and every result must equal node.
// (Own ToPrimitive code on an ArrayBuffer instance: handoff-talen.md.)

const plane = new Uint8Array(16);
for (let i = 0; i < plane.length; i++) {
  plane[i] = i;
}
const keys: any[] = JSON.parse('["buffer", 3, "byteOffset"]');

let calls = 0;
const other = {
  valueOf() {
    calls++;
    return 3;
  },
};
class Counter {
  valueOf() {
    calls++;
    return 4;
  }
  toString() {
    return "counter";
  }
  [Symbol.toPrimitive](hint: string) {
    calls++;
    return hint === "number" ? 5 : "five";
  }
}
const counter = new Counter();

function read(k: any): number {
  return plane[k] * 2;
}
for (const k of keys) {
  console.log("read", k, read(k), plane[0]);
  console.log("other", k, plane[k] + (other as any), plane[k] < (other as any), plane[0]);
  console.log("counter", k, plane[k] + (counter as any), plane[k] * (counter as any), plane[0]);
}
console.log("calls", calls, Array.from(plane).join(","));
