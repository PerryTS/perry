"use strict";
// A store that calls no program code can still throw: the accessor has no
// setter. Locals changed in the loop are current in the catch.
function run(view: Uint8Array, names: string[]) {
  let count = 0, sum = 0, last: any = null;
  for (let i = 0; i < view.length; i++) {
    try {
      count++;
      sum += view[i];
      last = { at: i, text: "t" + i };
      (view as any)[names[i % names.length]] = sum;
      sum += 100;
    } catch (e: any) {
      console.log("caught", e.name, i, count, sum, last.at, last.text);
    }
  }
  return [count, sum, last.at].join(" ");
}
function escape(view: Uint8Array, name: string) {
  let i = 0, held: any = null;
  try {
    for (; i < view.length; i++) { held = { i }; view[i] = i + 5; if (i === 2) (view as any)[name] = 1; }
  } catch (e: any) { return ["out", e.name, i, held.i, view.join(",")].join(" "); }
  return "none";
}
const view = new Uint8Array([1, 2, 3, 4]);
console.log(run(view, ["length", "plain", "byteLength", "more"]));
console.log(escape(view, ["len", "gth"].join("")));
console.log(view.length, (view as any).plain, (view as any).more);
