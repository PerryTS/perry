// A dense array whose stored elements change while a method walks it: each element is read as it is when the walk reaches it.
type Change = (a: any[], i: number) => void;
const changes: Record<string, Change> = {
  "delete ahead": (a, i) => { delete a[i + 1]; delete a[i + 3]; }, "delete behind": (a, i) => { if (i) delete a[i - 1]; }, "delete here": (a, i) => { delete a[i]; },
  "delete and store again": (a, i) => { delete a[i + 2]; a[i + 2] = "again " + i; }, "getter ahead": (a, i) => { if (i === 2) Object.defineProperty(a, 5, { get: () => "read " + a.length, configurable: true, enumerable: true }); }, "getter, then a value": (a, i) => { if (i === 1) Object.defineProperty(a, 4, { get: () => "g", configurable: true }); if (i === 2) Object.defineProperty(a, 4, { value: "v", writable: true, configurable: true, enumerable: true }); },
  "getter removed": (a, i) => { if (i === 1) Object.defineProperty(a, 6, { get: () => "g", configurable: true }); if (i === 3) delete a[6]; }, "object store": (a, i) => { a[i + 1] = { from: i }; }, "string store": (a, i) => { a[a.length - 1] = "last " + i; }, "undefined store": (a, i) => { a[i + 1] = undefined; },
  "length down and up": (a, i) => { if (i === 2) { a.length = 4; a.length = 9; a[7] = "seven"; } }, "length 0 and refill": (a, i) => { if (i === 2) { a.length = 0; for (let k = 0; k < 6; k++) a.push("r" + k); } }, "length up": (a, i) => { if (i === 1) a.length = 40; },
  "splice out": (a, i) => { if (i === 2) a.splice(3, 2); }, "splice in": (a, i) => { if (i === 2) a.splice(1, 1, "x", "y", { z: 1 }); }, "splice a hole in": (a, i) => { if (i === 1) a.splice(3, 1, ...(new Array(1) as any), "after"); },
  sort: (a, i) => { if (i === 2) a.sort((x, y) => (String(x) < String(y) ? 1 : -1)); }, "sort with a hole": (a, i) => { if (i === 2) { delete a[1]; a.sort(); } }, reverse: (a, i) => { if (i === 2) a.reverse(); }, "reverse with a hole": (a, i) => { if (i === 2) { delete a[0]; a.reverse(); } },
  copyWithin: (a, i) => { if (i === 1) a.copyWithin(4, 0, 3); }, "copyWithin with a hole": (a, i) => { if (i === 1) { delete a[0]; a.copyWithin(5, 0, 2); } }, unshift: (a, i) => { if (i === 2) a.unshift("u", 1.5); }, "shift and unshift": (a, i) => { a.unshift(a.shift(), "s" + i); a.pop(); },
  fill: (a, i) => { if (i === 2) a.fill({ filled: true }, 3, 6); }, "pop and push": (a, i) => { a.pop(); if (i & 1) a.push("p" + i, null); }, shift: (a) => { a.shift(); },
  freeze: (a, i) => { if (i === 1) Object.freeze(a); }, "read-only element": (a, i) => { if (i === 1) Object.defineProperty(a, 3, { value: "ro", writable: false }); }, "named property": (a, i) => { (a as any)["n" + i] = i; }, prototype: (a, i) => { if (i === 1) { delete a[4]; Object.setPrototypeOf(a, Object.create(Array.prototype, { 4: { value: "inherited" } })); } },
};
const contents: Record<string, () => any[]> = {
  numbers: () => [1, 2, 3, 4, 5, 6, 7, 8], doubles: () => [0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5], strings: () => ["a", "b", "a longer text", "d", "e", "f", "g", "h"], objects: () => [0, 1, 2, 3, 4, 5, 6, 7].map((id) => ({ id })),
  pushed: () => { const a: any[] = []; for (let i = 0; i < 8; i++) a.push(i * 2); return a; }, "a hole at the end": () => { const a: any[] = [1, "b", 3, 4, 5, 6, 7]; a.length = 8; return a; },
};
const show = (v: any): string => { const s = v === undefined ? "undefined" : JSON.stringify(v, (_k, x) => (x === undefined ? "undefined" : typeof x === "function" ? "function" : x)); return s.length > 220 ? s.slice(0, 160) + "#" + s.length : s; };
const methods: Record<string, (a: any[], run: (i: number) => void) => any> = {
  forEach: (a, run) => { const s: any[] = []; a.forEach((x, i) => { s.push(i, x); run(i); }); return s; }, map: (a, run) => a.map((x, i) => { run(i); return [x]; }), filter: (a, run) => a.filter((_x, i) => { run(i); return i !== 3; }), some: (a, run) => { const s: any[] = []; a.some((x, i) => { s.push(x); run(i); return false; }); return s; }, every: (a, run) => { const s: any[] = []; a.every((x, i) => { s.push(x); run(i); return true; }); return s; },
  find: (a, run) => { const s: any[] = []; a.find((x, i) => { s.push(x); run(i); return i === 6; }); return s; }, findIndex: (a, run) => { const s: any[] = []; a.findIndex((x, i) => { s.push(x); run(i); return false; }); return s; }, findLast: (a, run) => { const s: any[] = []; a.findLast((x, i) => { s.push(x); run(i); return false; }); return s; }, findLastIndex: (a, run) => { const s: any[] = []; a.findLastIndex((x, i) => { s.push(x); run(i); return false; }); return s; },
  flatMap: (a, run) => a.flatMap((x, i) => { run(i); return [x, i]; }), reduce: (a, run) => a.reduce((p, x, i) => { run(i); p.push(x); return p; }, [] as any[]),
};
// The changes that leave the array no longer than it was.
const same = Object.keys(changes).filter((c) => !["length up", "length down and up", "length 0 and refill", "splice in", "splice a hole in", "unshift", "shift and unshift", "pop and push"].includes(c));
const saved: Record<string, any> = {}; for (const m of Object.keys(methods)) saved[m] = (Array.prototype as any)[m];
for (const [c, change] of Object.entries(changes)) for (const [k, make] of Object.entries(contents)) {
  for (const [m, call] of Object.entries(methods)) {
    const a = make(); let r; try { r = show(call(a, (i) => change(a, i))); } catch (e: any) { r = e.name; } console.log(c + ", " + k + ", " + m + ":", r, "then", a.length);
  }
  if (!same.includes(c)) continue;
  // The same changes, made by the elements themselves.
  for (const [w, walk] of [["join", (a: any[]) => a.join("|")], ["JSON.stringify", (a: any[]) => JSON.stringify(a)], ["JSON.stringify, indent", (a: any[]) => JSON.stringify(a, null, 1)], ["flat", (a: any[]) => a.flat()]] as Array<[string, (a: any[]) => any]>) {
    const a = make(); let n = 0; const run = () => { if (!n++) { change(a, 2); change(a, 1); } return "ran"; };
    a[1] = w === "flat" ? Object.defineProperty([0, 1], 0, { get: run }) : { toString: run, toJSON: run }; let r; try { r = show(walk(a)); } catch (e: any) { r = e.name; } console.log(c + ", " + k + ", " + w + ":", r, "then", a.length);
  }
}
// Through the method taken from the prototype, with a callback that is not written in place.
const seen: any[] = [];
for (const m of ["forEach", "map", "filter", "some", "find", "findLast", "flatMap"]) { seen.length = 0; const c = [1, 2, 3, 4, 5, 6]; try { saved[m].call(c, (x: any, i: number) => { if (i === 1) { delete c[2]; (c as any)[3] = "s"; Object.defineProperty(c, 4, { get: () => "g", configurable: true }); } seen.push(x); return false; }); } catch (e: any) { seen.push(e.name); } console.log(m, "from the prototype:", show(seen)); }
export {};
