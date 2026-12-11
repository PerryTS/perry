// A prototype holder with ~40 own keys keeps most of them past its inline
// slots (the spill). Reads, stores, `in` and delete through the chain
// answer for those keys exactly as for inline ones.
"use strict";
const out: string[] = [];
function rdk(o: any, k: string): any {
  return o[k];
}
function warm(h: any, keys: string[]): void {
  for (let r = 0; r < 8; r++) for (const k of keys) rdk(h, k);
}
function fill_a20(h: any): void {
  h.a0 = 0 * 7;
  h.a1 = 1 * 7;
  h.a2 = 2 * 7;
  h.a3 = 3 * 7;
  h.a4 = 4 * 7;
  h.a5 = 5 * 7;
  h.a6 = 6 * 7;
  h.a7 = 7 * 7;
  h.a8 = 8 * 7;
  h.a9 = 9 * 7;
  h.a10 = 10 * 7;
  h.a11 = 11 * 7;
  h.a12 = 12 * 7;
  h.a13 = 13 * 7;
  h.a14 = 14 * 7;
  h.a15 = 15 * 7;
  h.a16 = 16 * 7;
  h.a17 = 17 * 7;
  h.a18 = 18 * 7;
  h.a19 = 19 * 7;
}
function mk_a20(): any {
  const h: any = JSON.parse('{}');
  fill_a20(h);
  warm(h, ["a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8", "a9", "a10", "a11", "a12", "a13", "a14", "a15", "a16", "a17", "a18", "a19"]);
  return h;
}
function fill_c40(h: any): void {
  h.c0 = 0 * 7;
  h.c1 = 1 * 7;
  h.c2 = 2 * 7;
  h.c3 = 3 * 7;
  h.c4 = 4 * 7;
  h.c5 = 5 * 7;
  h.c6 = 6 * 7;
  h.c7 = 7 * 7;
  h.c8 = 8 * 7;
  h.c9 = 9 * 7;
  h.c10 = 10 * 7;
  h.c11 = 11 * 7;
  h.c12 = 12 * 7;
  h.c13 = 13 * 7;
  h.c14 = 14 * 7;
  h.c15 = 15 * 7;
  h.c16 = 16 * 7;
  h.c17 = 17 * 7;
  h.c18 = 18 * 7;
  h.c19 = 19 * 7;
  h.c20 = 20 * 7;
  h.c21 = 21 * 7;
  h.c22 = 22 * 7;
  h.c23 = 23 * 7;
  h.c24 = 24 * 7;
  h.c25 = 25 * 7;
  h.c26 = 26 * 7;
  h.c27 = 27 * 7;
  h.c28 = 28 * 7;
  h.c29 = 29 * 7;
  h.c30 = 30 * 7;
  h.c31 = 31 * 7;
  h.c32 = 32 * 7;
  h.c33 = 33 * 7;
  h.c34 = 34 * 7;
  h.c35 = 35 * 7;
  h.c36 = 36 * 7;
  h.c37 = 37 * 7;
  h.c38 = 38 * 7;
  h.c39 = 39 * 7;
}
function mk_c40(): any {
  const h: any = JSON.parse('{}');
  fill_c40(h);
  warm(h, ["c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9", "c10", "c11", "c12", "c13", "c14", "c15", "c16", "c17", "c18", "c19", "c20", "c21", "c22", "c23", "c24", "c25", "c26", "c27", "c28", "c29", "c30", "c31", "c32", "c33", "c34", "c35", "c36", "c37", "c38", "c39"]);
  return h;
}
function fill_d40(h: any): void {
  h.d0 = 0 * 7;
  h.d1 = 1 * 7;
  h.d2 = 2 * 7;
  h.d3 = 3 * 7;
  h.d4 = 4 * 7;
  h.d5 = 5 * 7;
  h.d6 = 6 * 7;
  h.d7 = 7 * 7;
  h.d8 = 8 * 7;
  h.d9 = 9 * 7;
  h.d10 = 10 * 7;
  h.d11 = 11 * 7;
  h.d12 = 12 * 7;
  h.d13 = 13 * 7;
  h.d14 = 14 * 7;
  h.d15 = 15 * 7;
  h.d16 = 16 * 7;
  h.d17 = 17 * 7;
  h.d18 = 18 * 7;
  h.d19 = 19 * 7;
  h.d20 = 20 * 7;
  h.d21 = 21 * 7;
  h.d22 = 22 * 7;
  h.d23 = 23 * 7;
  h.d24 = 24 * 7;
  h.d25 = 25 * 7;
  h.d26 = 26 * 7;
  h.d27 = 27 * 7;
  h.d28 = 28 * 7;
  h.d29 = 29 * 7;
  h.d30 = 30 * 7;
  h.d31 = 31 * 7;
  h.d32 = 32 * 7;
  h.d33 = 33 * 7;
  h.d34 = 34 * 7;
  h.d35 = 35 * 7;
  h.d36 = 36 * 7;
  h.d37 = 37 * 7;
  h.d38 = 38 * 7;
  h.d39 = 39 * 7;
}
function mk_d40(): any {
  const h: any = JSON.parse('{}');
  fill_d40(h);
  warm(h, ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9", "d10", "d11", "d12", "d13", "d14", "d15", "d16", "d17", "d18", "d19", "d20", "d21", "d22", "d23", "d24", "d25", "d26", "d27", "d28", "d29", "d30", "d31", "d32", "d33", "d34", "d35", "d36", "d37", "d38", "d39"]);
  return h;
}
function fill_i40(h: any): void {
  h.i0 = 0 * 7;
  h.i1 = 1 * 7;
  h.i2 = 2 * 7;
  h.i3 = 3 * 7;
  h.i4 = 4 * 7;
  h.i5 = 5 * 7;
  h.i6 = 6 * 7;
  h.i7 = 7 * 7;
  h.i8 = 8 * 7;
  h.i9 = 9 * 7;
  h.i10 = 10 * 7;
  h.i11 = 11 * 7;
  h.i12 = 12 * 7;
  h.i13 = 13 * 7;
  h.i14 = 14 * 7;
  h.i15 = 15 * 7;
  h.i16 = 16 * 7;
  h.i17 = 17 * 7;
  h.i18 = 18 * 7;
  h.i19 = 19 * 7;
  h.i20 = 20 * 7;
  h.i21 = 21 * 7;
  h.i22 = 22 * 7;
  h.i23 = 23 * 7;
  h.i24 = 24 * 7;
  h.i25 = 25 * 7;
  h.i26 = 26 * 7;
  h.i27 = 27 * 7;
  h.i28 = 28 * 7;
  h.i29 = 29 * 7;
  h.i30 = 30 * 7;
  h.i31 = 31 * 7;
  h.i32 = 32 * 7;
  h.i33 = 33 * 7;
  h.i34 = 34 * 7;
  h.i35 = 35 * 7;
  h.i36 = 36 * 7;
  h.i37 = 37 * 7;
  h.i38 = 38 * 7;
  h.i39 = 39 * 7;
}
function mk_i40(): any {
  const h: any = JSON.parse('{}');
  fill_i40(h);
  warm(h, ["i0", "i1", "i2", "i3", "i4", "i5", "i6", "i7", "i8", "i9", "i10", "i11", "i12", "i13", "i14", "i15", "i16", "i17", "i18", "i19", "i20", "i21", "i22", "i23", "i24", "i25", "i26", "i27", "i28", "i29", "i30", "i31", "i32", "i33", "i34", "i35", "i36", "i37", "i38", "i39"]);
  return h;
}
function fill_k40(h: any): void {
  h.k0 = 0 * 7;
  h.k1 = 1 * 7;
  h.k2 = 2 * 7;
  h.k3 = 3 * 7;
  h.k4 = 4 * 7;
  h.k5 = 5 * 7;
  h.k6 = 6 * 7;
  h.k7 = 7 * 7;
  h.k8 = 8 * 7;
  h.k9 = 9 * 7;
  h.k10 = 10 * 7;
  h.k11 = 11 * 7;
  h.k12 = 12 * 7;
  h.k13 = 13 * 7;
  h.k14 = 14 * 7;
  h.k15 = 15 * 7;
  h.k16 = 16 * 7;
  h.k17 = 17 * 7;
  h.k18 = 18 * 7;
  h.k19 = 19 * 7;
  h.k20 = 20 * 7;
  h.k21 = 21 * 7;
  h.k22 = 22 * 7;
  h.k23 = 23 * 7;
  h.k24 = 24 * 7;
  h.k25 = 25 * 7;
  h.k26 = 26 * 7;
  h.k27 = 27 * 7;
  h.k28 = 28 * 7;
  h.k29 = 29 * 7;
  h.k30 = 30 * 7;
  h.k31 = 31 * 7;
  h.k32 = 32 * 7;
  h.k33 = 33 * 7;
  h.k34 = 34 * 7;
  h.k35 = 35 * 7;
  h.k36 = 36 * 7;
  h.k37 = 37 * 7;
  h.k38 = 38 * 7;
  h.k39 = 39 * 7;
}
function mk_k40(): any {
  const h: any = JSON.parse('{}');
  fill_k40(h);
  warm(h, ["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "k9", "k10", "k11", "k12", "k13", "k14", "k15", "k16", "k17", "k18", "k19", "k20", "k21", "k22", "k23", "k24", "k25", "k26", "k27", "k28", "k29", "k30", "k31", "k32", "k33", "k34", "k35", "k36", "k37", "k38", "k39"]);
  return h;
}
function fill_n40(h: any): void {
  h.n0 = 0 * 7;
  h.n1 = 1 * 7;
  h.n2 = 2 * 7;
  h.n3 = 3 * 7;
  h.n4 = 4 * 7;
  h.n5 = 5 * 7;
  h.n6 = 6 * 7;
  h.n7 = 7 * 7;
  h.n8 = 8 * 7;
  h.n9 = 9 * 7;
  h.n10 = 10 * 7;
  h.n11 = 11 * 7;
  h.n12 = 12 * 7;
  h.n13 = 13 * 7;
  h.n14 = 14 * 7;
  h.n15 = 15 * 7;
  h.n16 = 16 * 7;
  h.n17 = 17 * 7;
  h.n18 = 18 * 7;
  h.n19 = 19 * 7;
  h.n20 = 20 * 7;
  h.n21 = 21 * 7;
  h.n22 = 22 * 7;
  h.n23 = 23 * 7;
  h.n24 = 24 * 7;
  h.n25 = 25 * 7;
  h.n26 = 26 * 7;
  h.n27 = 27 * 7;
  h.n28 = 28 * 7;
  h.n29 = 29 * 7;
  h.n30 = 30 * 7;
  h.n31 = 31 * 7;
  h.n32 = 32 * 7;
  h.n33 = 33 * 7;
  h.n34 = 34 * 7;
  h.n35 = 35 * 7;
  h.n36 = 36 * 7;
  h.n37 = 37 * 7;
  h.n38 = 38 * 7;
  h.n39 = 39 * 7;
}
function mk_n40(): any {
  const h: any = JSON.parse('{}');
  fill_n40(h);
  warm(h, ["n0", "n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8", "n9", "n10", "n11", "n12", "n13", "n14", "n15", "n16", "n17", "n18", "n19", "n20", "n21", "n22", "n23", "n24", "n25", "n26", "n27", "n28", "n29", "n30", "n31", "n32", "n33", "n34", "n35", "n36", "n37", "n38", "n39"]);
  return h;
}
function fill_h4(h4: any): void {
  h4.a20 = 20;
  h4.a21 = 21;
  h4.a22 = 22;
  h4.a23 = 23;
  h4.a24 = 24;
  h4.a25 = 25;
  h4.a26 = 26;
  h4.a27 = 27;
  h4.a28 = 28;
  h4.a29 = 29;
  h4.a30 = 30;
  h4.a31 = 31;
  h4.a32 = 32;
  h4.a33 = 33;
  h4.a34 = 34;
  h4.a35 = 35;
  h4.a36 = 36;
  h4.a37 = 37;
  h4.a38 = 38;
  h4.a39 = 39;
  h4.a40 = 40;
  h4.a41 = 41;
  h4.a42 = 42;
  h4.a43 = 43;
}
function hot(o: any, keys: string[]): number {
  let s = 0;
  for (let r = 0; r < 300; r++) for (const k of keys) s += rdk(o, k) as number;
  return s;
}

// 1. Reads through one and two hops, computed and named, spilled and inline.
const h1 = mk_k40();
const r1: any = Object.create(h1);
const mid: any = Object.create(h1);
mid.own = 1;
const r2: any = Object.create(mid);
out.push("one=" + hot(r1, ["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "k9", "k10", "k11", "k12", "k13", "k14", "k15", "k16", "k17", "k18", "k19", "k20", "k21", "k22", "k23", "k24", "k25", "k26", "k27", "k28", "k29", "k30", "k31", "k32", "k33", "k34", "k35", "k36", "k37", "k38", "k39"]));
out.push("two=" + hot(r2, ["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "k9", "k10", "k11", "k12", "k13", "k14", "k15", "k16", "k17", "k18", "k19", "k20", "k21", "k22", "k23", "k24", "k25", "k26", "k27", "k28", "k29", "k30", "k31", "k32", "k33", "k34", "k35", "k36", "k37", "k38", "k39"]));
let nm = 0;
for (let r = 0; r < 300; r++) nm += r1.k0 + r1.k39 + r1.k30 + r2.k2 + r2.k38 + r2.k25;
out.push("named=" + nm);
out.push("inl=" + r1.k1 + " spl=" + r1.k39 + " r2=" + r2.k39 + " own=" + r2.own);

// 2. Stores shadowing a spilled data key.
const w1: any = Object.create(h1);
for (let r = 0; r < 300; r++) {
  const o: any = Object.create(h1);
  o.k35 = r;
  o["k36"] = r + 1;
  Object.assign(o, { k37: r + 2 });
  if (o.k35 !== r || o.k36 !== r + 1 || o.k37 !== r + 2) out.push("bad-shadow");
}
w1.k39 = "w";
(w1 as any)["k38"] = "x";
Object.assign(w1, { k37: "y" });
out.push("shadow=" + w1.k39 + w1.k38 + w1.k37 + " h=" + h1.k39 + h1.k38 + h1.k37);
out.push("ownkeys=" + Object.keys(w1).join(","));
const w2: any = Object.create(mid);
w2.k20 = 5;
out.push("w2=" + w2.k20 + " h=" + h1.k20 + " has=" + Object.hasOwn(w2, "k20") + Object.hasOwn(mid, "k20"));

// 3. A spilled non-writable key: a strict-mode store throws.
const h3 = mk_n40();
Object.defineProperty(h3, "n33", { value: "ro", writable: false, enumerable: true, configurable: true });
const r3: any = Object.create(h3);
let thr = 0;
for (let i = 0; i < 50; i++) {
  try {
    r3.n33 = i;
  } catch (e: any) {
    thr++;
  }
  try {
    r3["n33"] = i;
  } catch (e: any) {
    thr++;
  }
  r3.n34 = i;
}
out.push("thr=" + thr + " n33=" + r3.n33 + " n34=" + r3.n34 + " hn34=" + h3.n34 + " own33=" + Object.hasOwn(r3, "n33"));

// 4. A spilled accessor, with and without a setter.
const h4: any = mk_a20();
let log = "";
Object.defineProperty(h4, "withset", {
  get() {
    return "G" + this.a1;
  },
  set(v: any) {
    log += "s" + v;
  },
  enumerable: true,
  configurable: true,
});
Object.defineProperty(h4, "noset", {
  get() {
    return "N";
  },
  enumerable: true,
  configurable: true,
});
fill_h4(h4);
warm(h4, ["a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8", "a9", "a10", "a11", "a12", "a13", "a14", "a15", "a16", "a17", "a18", "a19", "a20", "a21", "a22", "a23", "a24", "a25", "a26", "a27", "a28", "a29", "a30", "a31", "a32", "a33", "a34", "a35", "a36", "a37", "a38", "a39", "a40", "a41", "a42", "a43"]);
const r4: any = Object.create(h4);
let g = "";
for (let i = 0; i < 100; i++) g = r4.withset + r4.noset + rdk(r4, "withset") + rdk(r4, "a43");
out.push("acc=" + g);
r4.withset = 1;
rdk(r4, "withset");
let nt = 0;
for (let i = 0; i < 20; i++) {
  try {
    r4.noset = i;
  } catch (e: any) {
    nt++;
  }
}
for (let i = 0; i < 20; i++) r4.withset = i;
out.push("log=" + log.length + " nt=" + nt + " own=" + Object.keys(r4).length);

// 5. Delete of a spilled key, then read/write through the chain.
const h5 = mk_d40();
const p5: any = Object.create(h5);
const q5: any = Object.create(p5);
out.push("d0=" + hot(q5, ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9", "d10", "d11", "d12", "d13", "d14", "d15", "d16", "d17", "d18", "d19", "d20", "d21", "d22", "d23", "d24", "d25", "d26", "d27", "d28", "d29", "d30", "d31", "d32", "d33", "d34", "d35", "d36", "d37", "d38", "d39"]));
delete h5.d36;
delete h5.d3;
out.push("gone=" + q5.d36 + q5.d3 + rdk(q5, "d36") + " in=" + ("d36" in q5) + ("d37" in q5));
q5.d36 = "mine";
p5.d3 = "pmine";
out.push("again=" + q5.d36 + rdk(q5, "d3") + " h=" + h5.d36 + h5.d3);
h5.d36 = "back";
out.push("back=" + rdk(p5, "d36") + rdk(q5, "d36"));
delete q5.d36;
out.push("back2=" + q5.d36);

// 6. A spilled value changed on the prototype after the hot loop.
const h6 = mk_c40();
const r6: any = Object.create(h6);
const ra: any = Object.create(r6);
let before = 0;
for (let r = 0; r < 400; r++) before += r6.c39 + rdk(ra, "c38");
h6.c39 = 1000;
h6.c38 = "s";
out.push("changed=" + before + " " + r6.c39 + " " + rdk(ra, "c38") + " " + rdk(r6, "c39"));
// A shadow on the middle hop of the same key.
r6.c39 = "mid";
out.push("shadowed=" + ra.c39 + rdk(ra, "c39") + " h=" + h6.c39);

// 7. `in`.
const h7 = mk_i40();
const r7: any = Object.create(Object.create(h7));
let cin = 0;
for (let r = 0; r < 300; r++) if ("i39" in r7 && "i0" in r7 && !("i40" in r7) && "i33" in r7) cin++;
delete h7.i33;
out.push("in=" + cin + ("i33" in r7) + ("i39" in r7) + ("toString" in r7));

// 8. A class prototype with many methods; statics through extends.
class Big {
  static s0 = 0;
  static s1 = 1;
  static s2 = 2;
  m0() { return 0; } m1() { return 1; } m2() { return 2; } m3() { return 3; }
  m4() { return 4; } m5() { return 5; } m6() { return 6; } m7() { return 7; }
  m8() { return 8; } m9() { return 9; } m10() { return 10; } m11() { return 11; }
  m12() { return 12; } m13() { return 13; } m14() { return 14; } m15() { return 15; }
  m16() { return 16; } m17() { return 17; } m18() { return 18; } m19() { return 19; }
  m20() { return 20; } m21() { return 21; } m22() { return 22; } m23() { return 23; }
  m24() { return 24; } m25() { return 25; } m26() { return 26; } m27() { return 27; }
  m28() { return 28; } m29() { return 29; } m30() { return 30; } m31() { return 31; }
  m32() { return 32; } m33() { return 33; } m34() { return 34; } m35() { return 35; }
  m36() { return 36; } m37() { return 37; } m38() { return 38; } m39() { return 39; }
  static t0() { return "t0"; } static t1() { return "t1"; } static t2() { return "t2"; }
  static t3() { return "t3"; } static t4() { return "t4"; } static t5() { return "t5"; }
  static t6() { return "t6"; } static t7() { return "t7"; } static t8() { return "t8"; }
  static t9() { return "t9"; } static t10() { return "t10"; } static t11() { return "t11"; }
  static t12() { return "t12"; } static t13() { return "t13"; } static t14() { return "t14"; }
  static t15() { return "t15"; } static t16() { return "t16"; } static t17() { return "t17"; }
  static t18() { return "t18"; } static t19() { return "t19"; } static t20() { return "t20"; }
  static t21() { return "t21"; } static t22() { return "t22"; } static t23() { return "t23"; }
  static t24() { return "t24"; } static t25() { return "t25"; } static t26() { return "t26"; }
  static t27() { return "t27"; } static t28() { return "t28"; } static t29() { return "t29"; }
}
class Mid extends Big {
  own() { return 100; }
}
class Leaf extends Mid {
  static leaf = 1;
}
const inst: any = new Leaf();
let ms = 0;
for (let r = 0; r < 300; r++) ms += inst.m39() + inst.m30() + inst.m1() + inst.m25() + inst.own() + rdk(inst, "m35")();
out.push("meth=" + ms);
let st = "";
for (let r = 0; r < 300; r++) st = (Leaf as any).t29() + (Leaf as any).t0() + rdk(Leaf, "t28")() + (Leaf as any).s2 + rdk(Leaf, "s0") + rdk(Mid, "t27")();
out.push("static=" + st);
(Leaf as any).s2 = "own-s2";
(Leaf as any).t29 = () => "patched";
Big.prototype.m39 = function () { return "m39*"; };
out.push("class=" + (Leaf as any).s2 + Big.s2 + (Leaf as any).t29() + inst.m39() + rdk(inst, "m39")());
Object.defineProperty(Big.prototype, "m38", { value: 1, writable: false, configurable: true });
let ct = 0;
for (let i = 0; i < 10; i++) {
  try {
    inst.m38 = i;
  } catch (e: any) {
    ct++;
  }
}
out.push("ct=" + ct + " " + typeof inst.m38 + " in=" + ("m37" in inst) + ("m40" in inst));
console.log(out.join("\n"));
