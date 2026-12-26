// Object spread, Object.assign and a rest copy the own indexes of an Array:
// an index only its prototype holds is not copied.
const T = (n: string, f: () => any) => { let r; try { r = JSON.stringify(f()); } catch (e: any) { r = e.name; } console.log(n, r); };
T("spread proto", () => { const s: any = [1, , 3]; Object.setPrototypeOf(s, { __proto__: Array.prototype, 1: 7, 5: 8, z: 1 }); return { ...s }; });
T("assign proto", () => { const s: any = [1, , 3]; Object.setPrototypeOf(s, { __proto__: Array.prototype, 1: 7, 5: 8, z: 1 }); return Object.assign({}, s); });
T("rest proto", () => { const s: any = [1, , 3]; Object.setPrototypeOf(s, { __proto__: Array.prototype, 1: 7 }); const { 0: a, ...r } = s; return [a, r]; });
T("spread key", () => { const s: any = [1, , 3]; Object.setPrototypeOf(s, { __proto__: Array.prototype, 1: 7 }); const o: any = { ...s }; return ["1" in o, Object.keys(o), Object.values(s), Object.entries(s)]; });
T("spread hidden", () => { const s: any = [1, 2]; Object.defineProperty(s, "0", { enumerable: false }); return { ...s }; });
