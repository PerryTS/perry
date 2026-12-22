// R-DEL-HOLE under collection: objects that live into the old generation
// lose a key there (the overflow table is allocated at the delete), take it
// back, and are read while the heap churns.
function mk(i: number): any { return { id: i, name: "n" + i, box: { v: i }, tag: i & 3 }; }
function rid(o: any) { return o.id; } function rbox(o: any) { return o.box; } function rname(o: any) { return o.name; }
function rnote(o: any) { return o.note; }
const keep: any[] = [];
for (let i = 0; i < 3000; i++) { const o = mk(i); if (i % 5 === 0) o.note = "note" + i; keep.push(o); }
let junk: any[] = []; let sum = 0;
for (let round = 0; round < 12; round++) {
  for (let i = 0; i < 20000; i++) junk.push({ r: round, i, s: "x" + i });
  junk = [];
  for (let i = round; i < keep.length; i += 7) {
    const o = keep[i];
    if ((i + round) % 3 === 0) delete o.box; else if ((i + round) % 3 === 1) { delete o.name; o.box = { v: i + round }; } else { o.name = "m" + round; delete o.tag; if (i % 2) o.note = "late" + round; else delete o.note; }
  }
  for (const o of keep) { const b = rbox(o); sum += rid(o) + (b ? b.v : -1) + (rname(o) ? rname(o).length : 0) + (rnote(o) ? rnote(o).length : 0); }
}
let present = 0; for (const o of keep) present += Object.keys(o).length;
console.log(sum, present, JSON.stringify(keep[7]), JSON.stringify(keep[14]), JSON.stringify(keep[2999]));
