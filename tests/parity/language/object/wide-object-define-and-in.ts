const N = 300; // past the keys-index threshold

// 1. Build a wide object via defineProperty getters (the Babel re-export shape),
//    with a mix of long and SSO-short (<=5 byte) keys.
const t: any = {};
Object.defineProperty(t, "__esModule", { value: true });
for (let i = 0; i < N; i++) {
  const k = i % 3 === 0 ? "k" + i : "longKey_" + i; // "k7" etc. are SSO-short
  if (k in t) continue;
  Object.defineProperty(t, k, { enumerable: true, configurable: true, get: () => i });
}
console.log("keys", Object.keys(t).length, "sample", t.k3, t.longKey_1);

// 2. Dedup: redefining every existing key must not grow the key set.
for (let i = 0; i < N; i++) {
  const k = i % 3 === 0 ? "k" + i : "longKey_" + i;
  Object.defineProperty(t, k, { enumerable: true, configurable: true, get: () => i * 2 });
}
console.log("after-redef keys", Object.keys(t).length, "val", t.k3, t.longKey_1);

// 3. Attribute retention on redefine (omitted attrs keep current values).
const w: any = {};
for (let i = 0; i < 50; i++) w["p" + i] = i;
Object.defineProperty(w, "p10", { value: 99, writable: false, enumerable: true, configurable: true });
Object.defineProperty(w, "p10", { value: 100 }); // omits attrs -> retained
const d = Object.getOwnPropertyDescriptor(w, "p10")!;
console.log("retention", d.value, d.writable, d.enumerable, d.configurable);

// 4. delete-then-redefine: shrink must not leave a stale index answer.
delete t.longKey_1;
console.log("deleted", "longKey_1" in t, Object.keys(t).length);
Object.defineProperty(t, "longKey_1", { enumerable: true, configurable: true, get: () => -1 });
console.log("readded", "longKey_1" in t, t.longKey_1, Object.keys(t).length);

// 4b. Redefining a NON-configurable accessor must throw (invariants still
//     enforced through the sidecar presence answer).
Object.defineProperty(t, "lockedKey", { enumerable: true, get: () => 7 });
let lockedThrew = false;
try { Object.defineProperty(t, "lockedKey", { get: () => 8 }); } catch { lockedThrew = true; }
console.log("nonconfigurable-redef-throws", lockedThrew, t.lockedKey);

// 5. Non-extensible wide object: NEW key throws, existing configurable redefine ok.
Object.preventExtensions(t);
let threw = false;
try { Object.defineProperty(t, "brandNew", { value: 1 }); } catch { threw = true; }
console.log("nonextensible-new-throws", threw);

// 6. `in` answers across the wide object.
console.log("in-checks", "k3" in t, "longKey_2" in t, "absent_xyz" in t, "__esModule" in t);

// 6b. `in` fast-path receiver-kind coverage: the ordinary-object fast path
//     must not change answers for any receiver kind (RegExp cells are
//     OBJECT-typed and must keep routing through the exotic arm).
{
  const rk: any[] = [];
  const oo = { a: 1 }; rk.push("a" in oo, "b" in oo, "toString" in oo);
  class K { x = 1; m() {} } const ki = new K(); rk.push("x" in ki, "m" in ki, "y" in ki);
  const ch = Object.create({ pp: 7 }); rk.push("pp" in ch, "zz" in ch);
  const ar = [1, 2]; rk.push(0 in ar, 2 in ar, "length" in ar, "map" in ar);
  const dt = new Date(); rk.push("getTime" in dt, "nope" in dt);
  const re = /x/; rk.push("lastIndex" in re, "exec" in re);
  const mp = new Map([["k", 1]]); rk.push("size" in mp, "k" in mp);
  const fr = Object.freeze({ fz: 1 }); rk.push("fz" in fr);
  const nl = Object.create(null); nl.nk = 1; rk.push("nk" in nl, "toString" in nl);
  rk.push("307" in { 307: true }, 307 in { 307: true });
  console.log("receiver-kinds", rk.join(","));
}

