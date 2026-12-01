// F15: old receivers (survive heavy allocation), pointer values move on delete
const out = [];
const keep = [];
for (let r = 0; r < 40; r++) keep.push({ a: "a" + r, b: { v: r }, c: "c" + r, d: [r], e: r + 0.5 });
let junk = [];
for (let i = 0; i < 300000; i++) { junk.push({ i, s: "x" + i }); if (junk.length > 5000) junk = []; }
for (let r = 0; r < 40; r++) { const o = keep[r]; o.b = { v: "fresh" + r }; o.d = ["young" + r]; o.c = "c" + r + "!"; }
for (let r = 0; r < 40; r++) delete keep[r][r % 2 ? "a" : "b"];
for (let i = 0; i < 300000; i++) { junk.push({ i, s: "y" + i }); if (junk.length > 5000) junk = []; }
for (let r = 0; r < 40; r += 7) out.push(JSON.stringify(keep[r]));
let sum = 0; for (const o of keep) sum += o.d[0].length + o.c.length + (o.b ? o.b.v.length : 0);
out.push(sum);
for (const o of keep) { delete o.c; o.z = { w: o.e }; }
for (let i = 0; i < 300000; i++) { junk.push({ i, s: "z" + i }); if (junk.length > 5000) junk = []; }
out.push(keep.map(o => Object.keys(o).join("")).slice(0, 4).join("|"), keep.reduce((s, o) => s + o.z.w + o.d[0].length, 0));
console.log(out.join("\n"));
