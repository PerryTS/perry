// A for-in visits a key a definition made enumerable, own or on the prototype
// chain, whatever the descriptor holds beside `enumerable: true` (ECMA-262
// 10.1.6.3, 14.7.5.9). What the loop stores under that key is read back by name.
class Mark { n = 4; }

// 1 a getter on a class prototype, on a superclass prototype
{ class A { a = 1; } class B extends A { b = 2; }
  Object.defineProperty(B.prototype, "own", { enumerable: true, get() { return 1; } });
  Object.defineProperty(A.prototype, "base", { enumerable: true, get() { return 1; } });
  const seen: any = {}; for (const k in new B() as any) seen[k] = new Mark();
  const v1: any = seen.own; if (v1) console.log("1 own", v1.n); else console.log("1 own", "absent"); const v2: any = seen.base; if (v2) console.log("1 base", v2.n); else console.log("1 base", "absent"); const v3: any = seen.b; if (v3) console.log("1 b", v3.n); else console.log("1 b", "absent"); }

// 2 a setter on an old-style function's prototype, by defineProperties
{ function F(this: any) { this.f = 1; }
  Object.defineProperties(F.prototype, { late: { enumerable: true, set(v: any) { } } });
  const seen: any = {}; for (const k in new (F as any)()) seen[k] = new Mark();
  const v4: any = seen.late; if (v4) console.log("2 late", v4.n); else console.log("2 late", "absent"); }

// 3 an accessor with neither function
{ const o: any = { a: 1 }; Object.defineProperty(o, "none", { enumerable: true, get: undefined });
  const p: any = { a: 1 }; Object.defineProperty(p, "none", { enumerable: true, set: undefined });
  const seen: any = {}; for (const k in o) seen[k] = new Mark(); const v5: any = seen.none; if (v5) console.log("3 get", v5.n); else console.log("3 get", "absent");
  const seen2: any = {}; for (const k in Object.create(p)) seen2[k] = new Mark(); const v6: any = seen2.none; if (v6) console.log("3 set", v6.n); else console.log("3 set", "absent"); }

// 4 a getter of the class body: not visited, until a definition says so
{ function F(this: any) { this.f = 1; } class C { get g() { return 3; } get h() { return 3; } get i() { return 3; } }
  F.prototype = C.prototype;
  const before: any = {}; for (const k in new (F as any)()) before[k] = new Mark(); const v7: any = before.g; if (v7) console.log("4 before", v7.n); else console.log("4 before", "absent");
  Object.defineProperty(C.prototype, "g", { enumerable: true });
  (C.prototype as any).__defineGetter__("h", () => 5);
  const seen: any = {}; for (const k in new (F as any)()) seen[k] = new Mark();
  const v8: any = seen.g; if (v8) console.log("4 defined", v8.n); else console.log("4 defined", "absent"); const v9: any = seen.h; if (v9) console.log("4 legacy", v9.n); else console.log("4 legacy", "absent"); const v10: any = seen.i; if (v10) console.log("4 untouched", v10.n); else console.log("4 untouched", "absent"); }

// 5 a definition that is not enumerable
{ class D { d = 1; } Object.defineProperty(D.prototype, "hidden", { get() { return 1; } });
  const seen: any = {}; for (const k in new D() as any) seen[k] = new Mark(); const v11: any = seen.hidden; if (v11) console.log("5 hidden", v11.n); else console.log("5 hidden", "absent"); }

// 6 defined after the loop's function ran, `enumerable` set after the literal
{ class E { e = 1; } const seen: any = {};
  function walk(o: any): void { for (const k in o) seen[k] = new Mark(); }
  walk(new E()); const v12: any = seen.late; if (v12) console.log("6 first", v12.n); else console.log("6 first", "absent");
  const d: any = { get() { return 1; } }; d.enumerable = true;
  Object.defineProperty(E.prototype, "late", d); walk(new E()); const v13: any = seen.late; if (v13) console.log("6 second", v13.n); else console.log("6 second", "absent"); }

// 7 index keys defined in a loop on a prototype
{ class G { g = 1; } for (let i = 0; i < 3; i++) Object.defineProperty(G.prototype, i, { enumerable: true, get() { return i; } });
  const seen: any = {}; for (const k in new G() as any) seen[k] = new Mark(); const v14: any = seen[1]; if (v14) console.log("7 index", v14.n); else console.log("7 index", "absent"); const v15: any = seen[7]; if (v15) console.log("7 none", v15.n); else console.log("7 none", "absent"); }
