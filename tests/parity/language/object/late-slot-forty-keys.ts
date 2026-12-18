// R-LATE-SLOTS: a literal that gets 40 keys from named stores after birth. Some
// are never stored on some objects, the values are heap objects, keys are
// deleted and added again, and the collector runs (and moves) in between.
type V = { id: number; tag: string } | number[] | string;
function churn(n: number) { let k: unknown[] = []; for (let i = 0; i < n; i++) k = [k.length, { i }, "c" + i]; return k.length; }
const all: any[] = [];
function make(id: number) { const o: any = { id, first: { id, tag: "first" } }; all.push(o); return o; }
function fill(o: any, upto: number) {
  if (upto > 0) o.k0 = { id: o.id * 100 + 0, tag: "k0" };
  if (upto > 1) o.k1 = [o.id, 1, o.id + 1];
  if (upto > 2) o.k2 = "s" + o.id + "_2";
  if (upto > 3) o.k3 = { id: o.id * 100 + 3, tag: "k3" };
  if (upto > 4) o.k4 = [o.id, 4, o.id + 4];
  if (upto > 5) o.k5 = "s" + o.id + "_5";
  if (upto > 6) o.k6 = { id: o.id * 100 + 6, tag: "k6" };
  if (upto > 7) o.k7 = [o.id, 7, o.id + 7];
  if (upto > 8) o.k8 = "s" + o.id + "_8";
  if (upto > 9) o.k9 = { id: o.id * 100 + 9, tag: "k9" };
  if (upto > 10) o.k10 = [o.id, 10, o.id + 10];
  if (upto > 11) o.k11 = "s" + o.id + "_11";
  if (upto > 12) o.k12 = { id: o.id * 100 + 12, tag: "k12" };
  if (upto > 13) o.k13 = [o.id, 13, o.id + 13];
  if (upto > 14) o.k14 = "s" + o.id + "_14";
  if (upto > 15) o.k15 = { id: o.id * 100 + 15, tag: "k15" };
  if (upto > 16) o.k16 = [o.id, 16, o.id + 16];
  if (upto > 17) o.k17 = "s" + o.id + "_17";
  if (upto > 18) o.k18 = { id: o.id * 100 + 18, tag: "k18" };
  if (upto > 19) o.k19 = [o.id, 19, o.id + 19];
  if (upto > 20) o.k20 = "s" + o.id + "_20";
  if (upto > 21) o.k21 = { id: o.id * 100 + 21, tag: "k21" };
  if (upto > 22) o.k22 = [o.id, 22, o.id + 22];
  if (upto > 23) o.k23 = "s" + o.id + "_23";
  if (upto > 24) o.k24 = { id: o.id * 100 + 24, tag: "k24" };
  if (upto > 25) o.k25 = [o.id, 25, o.id + 25];
  if (upto > 26) o.k26 = "s" + o.id + "_26";
  if (upto > 27) o.k27 = { id: o.id * 100 + 27, tag: "k27" };
  if (upto > 28) o.k28 = [o.id, 28, o.id + 28];
  if (upto > 29) o.k29 = "s" + o.id + "_29";
  if (upto > 30) o.k30 = { id: o.id * 100 + 30, tag: "k30" };
  if (upto > 31) o.k31 = [o.id, 31, o.id + 31];
  if (upto > 32) o.k32 = "s" + o.id + "_32";
  if (upto > 33) o.k33 = { id: o.id * 100 + 33, tag: "k33" };
  if (upto > 34) o.k34 = [o.id, 34, o.id + 34];
  if (upto > 35) o.k35 = "s" + o.id + "_35";
  if (upto > 36) o.k36 = { id: o.id * 100 + 36, tag: "k36" };
  if (upto > 37) o.k37 = [o.id, 37, o.id + 37];
  if (upto > 38) o.k38 = "s" + o.id + "_38";
  if (upto > 39) o.k39 = { id: o.id * 100 + 39, tag: "k39" };
}
function read(o: any): string {
  const parts: string[] = [];
  { const v = o.k0; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k1; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k2; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k3; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k4; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k5; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k6; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k7; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k8; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k9; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k10; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k11; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k12; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k13; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k14; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k15; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k16; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k17; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k18; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k19; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k20; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k21; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k22; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k23; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k24; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k25; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k26; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k27; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k28; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k29; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k30; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k31; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k32; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k33; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k34; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k35; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k36; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k37; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k38; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  { const v = o.k39; parts.push(v === undefined ? "-" : typeof v === "string" ? v : Array.isArray(v) ? "a" + v[2] : v.tag + v.id); }
  return parts.join(" ");
}
function drop(o: any) { delete o.k3; delete o.k17; delete o.k39; delete o.first; }
function readd(o: any) { o.k17 = { id: -o.id, tag: "again" }; o.k39 = [0, 0, o.id * 7]; o.first = "back"; }
function shape(o: any) { return Object.keys(o).length + ":" + Object.keys(o).slice(-4).join(",") + ":" + ("k3" in o) + ("k17" in o) + ("k20" in o); }
const upto = [40, 0, 1, 13, 39, 40, 27, 40];
for (let i = 0; i < upto.length; i++) { fill(make(i), upto[i]); churn(1500); }
for (const o of all) console.log(o.id, shape(o), read(o));
churn(20000);
drop(all[0]); drop(all[1]); drop(all[5]);
churn(20000);
for (const o of [all[0], all[1], all[5]]) console.log(o.id, shape(o), read(o), o.first);
readd(all[0]); readd(all[1]); fill(all[2], 40); fill(all[7], 40);
churn(20000);
for (const o of all) console.log(o.id, shape(o), read(o), typeof o.first);
let sum = 0;
for (let r = 0; r < 400; r++) {
  const o = make(1000 + r); fill(o, r % 41); if (r % 3 === 0) drop(o); if (r % 6 === 0) readd(o);
  if (r % 50 === 0) churn(4000);
  sum += read(o).length + Object.keys(o).length;
}
console.log(sum, all.length, JSON.stringify(all[407]).length, read(all[407]));
console.log(JSON.stringify({ ...all[0] }).length, Object.keys({ ...all[5] }).join(","));
