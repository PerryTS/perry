// @ts-nocheck
// for-in over overflow-table receivers mutated mid-loop (deletes shift entries, adds append, growth
// compacts): the compiled table arm must re-check the snapshot key at base+i and the table length.
const UK = (process.argv.length > 99 ? "q" : "a,b,c,d,e,z,y").split(",");
function mk(keys, base) { const o = {}; for (let j = 0; j < keys.length; j++) o[keys[j]] = base + j; return o; }
function rm(o, k) { delete o[k]; }
function put(o, k, v) { o[k] = v; }
function line(o) { const s = []; for (const k in o) s.push(k + "=" + String(o[k])); return s.join(","); }
function mut1(base, n) { const o = mk(UK.slice(0, 5), base); const s = []; for (const k in o) { if (k === UK[0]) { for (let q = 0; q < n.length; q++) rm(o, UK[n[q]]); } s.push(k + "=" + o[k]); } return s.join(",") + "|" + line(o); }
function mut2(base) { const o = mk(UK.slice(0, 5), base); const s = []; for (const k in o) { if (k === UK[0]) { rm(o, UK[1]); put(o, UK[5], 7); rm(o, UK[4]); put(o, UK[6], 8); } s.push(k + "=" + o[k]); } return s.join(",") + "|" + line(o); }
function mut3(base) { const o = mk(UK.slice(0, 5), base); const s = []; for (const k in o) { if (k === UK[0]) { rm(o, UK[2]); for (let q = 0; q < 40; q++) put(o, "x" + q, q); put(o, UK[2], 5); } s.push(k + "=" + o[k]); } return s.join(",") + "|" + line(o).length; }
const BK = (process.argv.length > 99 ? "q" : "k0,k1,k2,k3,k4,k5,k6,k7,k8,k9,k10,k11,n").split(",");
function mut4(base, last) { const o = mk(BK.slice(0, 12), base); const s = []; for (const k in o) { if (k === BK[0]) { for (let q = 1; q < 11; q++) rm(o, BK[q]); put(o, BK[12], 99); if (last === 1) put(o, "p", 1); if (last === 2) rm(o, BK[11]); } s.push(k + "=" + o[k]); } return s.join(",") + "|" + line(o); }
const out = [];
for (let r = 0; r < 3; r++) out.push(mut1(200, [1]), mut1(210, [4]), mut1(220, [1, 4]), mut1(230, [3, 4]), mut1(240, [0, 2]), mut2(250), mut3(260));
out.push(mut4(300, 0), mut4(310, 1), mut4(320, 2));
console.log(out.join("\n"));
