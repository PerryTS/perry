// A method slot of an object literal whose shape record is a program image
// record (a ConstFn seed) is overwritten and then called: the record learns
// that the slot is no longer one fixed function, and every later call must
// take the new value. `wide` has its methods at the last two lanes of the record's
// first word (30, 31) and one more past them (slot 34).
// With CONSTFN_IMAGE_HOLD set the program waits for stdin before and after
// the overwrites, so a harness can read the records from outside.
import { readSync } from "node:fs";

const held = process.env.CONSTFN_IMAGE_HOLD !== undefined;
function hold(stage: string) {
  if (!held) return;
  console.log("hold " + stage);
  readSync(0, Buffer.alloc(1), 0, 1, null);
}

function makeSmall(n: number) {
  return { base: n, twice(x: number) { return x * 2; }, label() { return "small"; } };
}

function makeWide(n: number) {
  return {
    f0: n, f1: n, f2: n, f3: n, f4: n, f5: n, f6: n, f7: n, f8: n, f9: n,
    f10: n, f11: n, f12: n, f13: n, f14: n, f15: n, f16: n, f17: n, f18: n, f19: n,
    f20: n, f21: n, f22: n, f23: n, f24: n, f25: n, f26: n, f27: n, f28: n, f29: n,
    far(x: number) { return x + 30; },
    last() { return "wide"; },
    g0: n, g1: n,
    past(x: number) { return x + 34; },
  };
}

function callSmall(o: any, x: number) { return o.twice(x) + ":" + o.label(); }
function callWide(o: any, x: number) { return o.far(x) + ":" + o.last() + ":" + o.past(x); }

const small = [makeSmall(1), makeSmall(2), makeSmall(3)] as any[];
const wide = [makeWide(1), makeWide(2), makeWide(3)] as any[];
for (let i = 0; i < 100; i++) {
  callSmall(small[i % 3], i);
  callWide(wide[i % 3], i);
}
console.log(small.map((o, i) => callSmall(o, i)).join(" "), wide.map((o, i) => callWide(o, i)).join(" "));
hold("before");

// Another function, then a value that is no function.
const overwrite = process.env.CONSTFN_IMAGE_SKIP === undefined;
if (overwrite) {
  small[1].twice = function (x: number) { return x * 3 + this.base; };
  wide[1].far = (x: number) => x - 30;
  wide[1].past = (x: number) => x - 34;
}
console.log(small.map((o, i) => callSmall(o, i)).join(" "), wide.map((o, i) => callWide(o, i)).join(" "));
if (overwrite) {
  small[2].label = 7;
  wide[2].last = "text";
}
for (const f of [() => callSmall(small[2], 1), () => callWide(wide[2], 1)]) {
  try { console.log(f()); } catch (e) { console.log((e as Error).constructor.name); }
}
// Fresh births of the same literals still have the original methods.
console.log(callSmall(makeSmall(4), 4), callWide(makeWide(4), 4));
console.log(callSmall(small[0], 5), callWide(wide[0], 5));
hold("after");
