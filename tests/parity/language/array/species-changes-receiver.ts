// An own `constructor` getter changes the array while the method creates its result.
const name = (x: any) => x === undefined ? "u" : typeof x === "object" ? String(x && x.k) : typeof x + ":" + String(x);
const churn = () => { let t: any[] = []; for (let i = 0; i < 20000; i++) { t = [i, { k: "z" + i }, t.length]; } return t.length; };
const N = 60;
const changes: Record<string, (a: any[]) => void> = {
  shift: (a) => { for (let i = 0; i < 40; i++) a.shift(); }, "shift, long": (a) => { for (let i = 0; i < 40; i++) a.shift(); a.length = 2000000; },
  shorter: (a) => { a.length = 5; }, longer: (a) => { for (let i = 0; i < 100; i++) a.push({ k: "x" + i }); }, "shorter, longer": (a) => { a.length = 0; for (let i = 0; i < 20; i++) a.push({ k: "y" + i }); },
};
const make = (change: (a: any[]) => void) => { const a: any[] = []; for (let i = 0; i < N; i++) a.push({ k: "e" + i }); let first = true;
  Object.defineProperty(a, "constructor", { configurable: true, get() { if (first) { first = false; change(a); } return Array; } }); return a; };
const ops: Record<string, (a: any[]) => any> = {
  "splice 0,1": (a) => a.splice(0, 1), "splice 10,20": (a) => a.splice(10, 20), "splice 50,5,x": (a) => a.splice(50, 5, { k: "n" }), "splice 1,0,x": (a) => a.splice(1, 0, { k: "n" }),
  slice: (a) => a.slice(), "slice 30": (a) => a.slice(30), concat: (a) => a.concat([1, 2]), map: (a) => a.map((x) => x), filter: (a) => a.filter(() => true), flat: (a) => a.flat(), flatMap: (a) => a.flatMap((x) => x),
};
const text = (v: any) => { if (!Array.isArray(v)) return String(v); const s: string[] = []; for (let i = 0; i < Math.min(v.length, 170); i++) s.push(name(v[i])); while (s.length && s[s.length - 1] === "u") s.pop(); return v.length + " " + s.join(","); };
for (const op of Object.keys(ops)) for (const ch of Object.keys(changes)) {
  const a = make(changes[ch]); let r: any; try { r = ops[op](a); } catch (e: any) { r = "throws " + e.name; }
  churn(); console.log(op, "|", ch, "|", text(r)); console.log("  left", text(a)); a.push({ k: "end" }); churn(); console.log("  end", a.length, name(a[a.length - 1]), text(a).length);
}
export {};
