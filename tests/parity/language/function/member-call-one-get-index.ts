// As member-call-one-get.ts, for a Number key and for a replaced [[Prototype]] of a builtin receiver.
const out: string[] = [];
const t = (n: string, f: any) => { let r; try { r = "= " + String(f()); } catch (e) { r = String(e); } console.log(n, "[" + out.splice(0).join() + "]", r); };
const arg = (): any => { out.push("arg"); return 1; };
for (const v of [undefined, null, 3, (x: any) => x + 1] as any[]) {
  const n = typeof v + String(v === null);
  const o: any = { get 5() { out.push("get"); return v; } }; let i = 5;
  t("literal key " + n, () => o[5](1)); t("number key " + n, () => o[i](1)); t("number key arg " + n, () => o[i](arg()));
  const inh: any = Object.create(o); t("inherited " + n, () => inh[i](1)); t("inherited arg " + n, () => inh[i](arg()));
  const d: any = { 5: v }; t("data " + n, () => d[i](1)); t("data arg " + n, () => d[i](arg()));
  class K { get 5(): any { out.push("get"); return v; } } const k: any = new K(); t("class " + n, () => k[i](1)); t("class arg " + n, () => k[i](arg()));
  const p: any = new Proxy({}, { get(_t, key) { out.push("trap " + String(key)); return v; } }); t("proxy " + n, () => p[i](1)); t("proxy arg " + n, () => p[i](arg()));
  const acc: any = { get z() { out.push("get"); return v; } };
  for (const [name, r] of [["map", new Map()], ["set", new Set()], ["date", new Date(0)], ["promise", Promise.resolve(1)], ["error", new Error("x")], ["regexp", /x/], ["weakset", new WeakSet()], ["typed", new Uint8Array(1)], ["float", new Float64Array(1)], ["array", [1]]] as any[]) { Object.setPrototypeOf(r, acc); t(name + " arg " + n, () => r.z(arg())); t(name + " " + n, () => r.z(1)); }
}
class M { 3() { return "three"; } } const m: any = new M(); let j = 3; t("numeric method", () => m[j]()); const fns: any = [() => "zero"]; let q = 0; t("array element", () => fns[q]()); q = 1; t("array hole", () => fns[q]());
