// structuredClone reached indirectly: the transferred buffer is detached on every route.
function sum(a: Float32Array): string { let s = 0, u = 0; for (let i = 0; i < 4; i++) { const v: any = a[i]; if (v === undefined) u++; else s += v; } return s + "/" + u + "/" + a.length; }
function r1(): void { const ta = new Float32Array([1, 2, 3, 4]); const f = structuredClone; f(0, { transfer: [ta.buffer] }); console.log("alias", sum(ta)); }
function r2(): void { const ta = new Float32Array([1, 2, 3, 4]); structuredClone.call(null, 0, { transfer: [ta.buffer] }); console.log("call", sum(ta)); }
function r3(): void { const ta = new Float32Array([1, 2, 3, 4]); structuredClone.apply(undefined, [0, { transfer: [ta.buffer] }]); console.log("apply", sum(ta)); }
function r4(): void { const ta = new Float32Array([1, 2, 3, 4]); const g = structuredClone.bind(null, 0); g({ transfer: [ta.buffer] }); console.log("bind", sum(ta)); }
function r5(): void { const ta = new Float32Array([1, 2, 3, 4]); (globalThis as any)["structured" + "Clone"](0, { transfer: [ta.buffer] }); console.log("global", sum(ta)); }
function r6(): void { const ta = new Float32Array([1, 2, 3, 4]); const list: any = []; list[Symbol.iterator] = function () { return [ta.buffer].values(); }; const f = structuredClone; f(0, { transfer: list }); console.log("alias-iter", sum(ta)); }
function r7(): void { const ta = new Float32Array([1, 2, 3, 4]); const list: any = []; list[Symbol.iterator] = function () { return [ta.buffer].values(); }; structuredClone.call(null, 0, { transfer: list }); console.log("call-iter", sum(ta)); }
function r8(): void { const ta = new Float32Array([1, 2, 3, 4]); Reflect.apply(structuredClone, null, [0, { transfer: new Set([ta.buffer]) }]); console.log("reflect-set", sum(ta)); }
function r9(): void { const ta = new Float32Array([1, 2, 3, 4]); const h = (c: any) => c(0, { transfer: [ta.buffer] }); h(structuredClone); console.log("param", sum(ta)); }
r1(); r2(); r3(); r4(); r5(); r6(); r7(); r8(); r9();
