// R-NUM-KEY: a Number property key is the name its ToString spells, on
// every key path and every receiver kind; exotic receivers keep their
// element handling.
const KEYS: any[] = [3, "3", -0, "0", "-0", 1.5, "1.5", NaN, "NaN", 1e21, "1e+21", -1, "-1", "03", "+3", 4294967295, "4294967295", 4294967294];

function probe(name: string, o: any) {
  const out: string[] = [];
  for (const k of KEYS) {
    let r = "";
    try {
      o[k] = 7;
      r += String(o[k]);
      Object.defineProperty(o, k, { value: 8, writable: true, enumerable: true, configurable: true });
      r += "," + String(o[k]) + "," + (k in o) + "," + Object.hasOwn(o, k);
      delete o[k];
      r += "," + (k in o);
    } catch (e: any) {
      r += "!" + e.constructor.name;
    }
    out.push(String(k) + "=" + r);
  }
  console.log(name, out.join(" "), Object.keys(o).length, o.length);
}

class P { x = 1; y = "s"; }
probe("instance", new P());
probe("literal", { x: 1, y: "s" });
probe("array", [1, 2, 3]);
probe("typed", new Uint8Array(4));
probe("wrapper", new String("ab"));
probe("args", (function (a: any, b: any) { return arguments; } as any)(1, 2));

// Constant keys, written as Number and as String, on each path.
const o: any = { x: 1 };
let calls = 0;
Object.defineProperty(o, 3, { get() { calls++; return "three"; }, configurable: true });
console.log(o.x, o[3], o["3"], calls, 3 in o, "3" in o, Object.hasOwn(o, 3));
delete o[3];
console.log(3 in o, o[3]);
o["5"] = 50;
const r5 = o[5];
console.log(typeof r5, r5 + 1);
o[-0] = "z"; console.log(o["0"], o[0]);
o[1.5] = "f"; console.log(o["1.5"], 1.5 in o);
o[NaN] = "n"; console.log(o["NaN"], NaN in o);
o[1e21] = "e"; console.log(o["1e+21"]);
o["03"] = "s"; console.log(o[3], o["03"]);
console.log(Object.keys(o).join(","));

// Typed arrays: a numeric name is an element or nothing.
const ta = new Uint8Array(2);
ta["1"] = 300; ta[1.5] = 9; (ta as any)["-0"] = 4;
console.log(ta[1], ta[1.5], (ta as any)["-0"], ta[0], Object.keys(ta).join(","));
try { Object.defineProperty(ta, 5, { value: 1 }); console.log("no throw"); } catch (e: any) { console.log("define 5:", e.constructor.name); }
try { Object.defineProperty(ta, 1, { get() { return 1; } }); console.log("no throw"); } catch (e: any) { console.log("define getter:", e.constructor.name); }
const v = ta[1];
console.log(typeof v, v + 1);

// 2^32-1 is no array index: on an array it is a named key.
const big: any = [1, 2];
big[4294967295] = 5; big["4294967294"] = 6;
console.log(big.length, big[4294967295], Object.keys(big).join(","));
delete big[4294967295];
console.log(big.length, 4294967295 in big);

// A loop counter key on an ordinary object: numeric names only.
const q: any = { name: "q" };
for (let i = 0; i < 3; i++) q[i] = i * 2;
console.log(q.name.length, q[1], Object.keys(q).join(","));

// A Proxy's traps get the key as a String.
const log: string[] = [];
const p: any = new Proxy({} as any, {
  get(t, k) { log.push("get " + typeof k + " " + String(k)); return 1; },
  has(t, k) { log.push("has " + typeof k + " " + String(k)); return true; },
  set(t, k, v) { log.push("set " + typeof k + " " + String(k)); return true; },
  defineProperty(t, k, d) { log.push("dp " + typeof k + " " + String(k)); return Reflect.defineProperty(t, k, d); },
  deleteProperty(t, k) { log.push("del " + typeof k + " " + String(k)); return true; },
});
const a1 = p[3], a2 = p["3"], a3 = p[1.5];
console.log(a1, a2, a3, "3" in p);
p[3] = 1;
Object.defineProperty(p, 3, { value: 1, configurable: true });
delete p[3];
const j: any = Math.random() < 2 ? 4 : "x";
delete p[j];
console.log(log.join("\n"));
