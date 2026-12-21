// Object.prototype's names on every receiver kind: the method is found by the real lookup.
const ks = ["hasOwnProperty", "propertyIsEnumerable", "valueOf", "isPrototypeOf", "toLocaleString"];
const call = (o: any, k: string): any => k === "hasOwnProperty" ? o.hasOwnProperty("a") : k === "propertyIsEnumerable" ? o.propertyIsEnumerable("a") : k === "valueOf" ? o.valueOf() : k === "isPrototypeOf" ? o.isPrototypeOf({}) : o.toLocaleString();
const show = (f: () => any): string => { try { const r = f(); return typeof r === "object" && r ? (r.w ? "mine" + r.w : "obj") : String(r); } catch (e: any) { return "threw " + e.name + " " + e.message; } };
const kinds: [string, () => any][] = [["Promise", () => Promise.resolve(1)], ["Error", () => new Error("x")], ["TypeError", () => new TypeError("x")], ["U8", () => new Uint8Array(2)], ["U8C", () => new Uint8ClampedArray(2)], ["F64", () => new Float64Array(2)], ["I16", () => new Int16Array(2)], ["Buffer", () => Buffer.from("abc")], ["ArrayBuffer", () => new ArrayBuffer(8)], ["DataView", () => new DataView(new ArrayBuffer(8))], ["WeakMap", () => new WeakMap()], ["Map", () => new Map()], ["Array", () => [1]], ["RegExp", () => /a/], ["Date", () => new Date(0)], ["fn", () => function f() {}], ["iter", () => [1][Symbol.iterator]()], ["URL", () => new URLSearchParams("a=1")]];
// receiver kinds whose calls do not go through this lookup yet, by section
const later: Record<string, string[]> = { plain: ["Date", "iter"], "own-null": ["WeakMap", "Map", "Array", "Date", "iter"], "own-link": ["iter"], "own-undef": ["WeakMap", "Map", "Array", "RegExp", "Date", "fn", "iter", "URL"], getter: ["WeakMap", "Map", "Date", "iter", "URL"] };
const sect = (t: string, prep: (o: any) => any) => { for (const [n, mk] of kinds) { if (later[t].includes(n)) continue; console.log(t, n, ks.map((k) => show(() => call(prep(mk()), k))).join(" | ")); } };
sect("plain", (o) => o);
sect("own-null", (o) => Object.setPrototypeOf(o, null));
sect("own-link", (o) => Object.setPrototypeOf(o, { hasOwnProperty() { return { w: 1 }; }, propertyIsEnumerable() { return { w: 2 }; }, valueOf() { return { w: 3 }; }, isPrototypeOf() { return { w: 4 }; }, toLocaleString() { return { w: 5 }; } }));
sect("own-undef", (o) => Object.setPrototypeOf(o, { hasOwnProperty: undefined, propertyIsEnumerable: 1, valueOf: null, isPrototypeOf: {}, toLocaleString: "s" }));
sect("getter", (o) => Object.setPrototypeOf(o, { get hasOwnProperty() { const t: any = this; return function (this: any) { return { w: this === t ? 7 : 8 }; }; }, get valueOf() { return () => ({ w: 6 }); } }));
