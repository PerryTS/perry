function t(n: string, f: () => any) { let r: any; try { r = f(); } catch (e: any) { r = "throws " + e.name + ": " + e.message; } console.log(n, r); }
const I = 4294967294;
t("assign idx", () => { const a: any = Object.assign([], { [I]: 1 }); return a.length + "," + a[I] + Object.keys(a); });
t("assign idx+", () => { const a: any = Object.assign([], { 4294967295: 1 }); return a.length + "," + a[4294967295] + Object.keys(a); });
t("direct idx", () => { const a: any = []; a[I] = 4; return a.length + "," + a[I] + Object.keys(a); });
t("spread idx", () => { const a: any = []; a[I] = 4; const o: any = { ...a }; return Object.keys(o) + "," + o[I]; });
t("sparse symbol and names", () => { const a: any = [1]; a[5000000] = 2; a.x = 3; a[Symbol.for("s")] = 4; const o: any = { ...a }; return Object.keys(o) + "," + o[Symbol.for("s")] + JSON.stringify(Object.assign([], a).length); });
t("sparse rest", () => { const a: any = [1, 2]; a[I] = 3; const { 0: z, ...r } = a; return Object.keys(r) + "," + r[I]; });
