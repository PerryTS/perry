// R-DEL-HOLE + R-WORD-UNSTABLE: three literals with no late key at one read
// site; a delete on one installs its overflow table (the layout word
// changes), the site still reads each literal's own slot.
function site(o: any) { return o.pv; }
const a: any = { pv: 1 };
const b: any = { x: 1, pv: 2 };
const c: any = { x: 1, y: 2, pv: 3 };
console.log(site(a), site(b), site(c));
delete b.x;
console.log(site(a), site(b), site(c), JSON.stringify(b));
delete c.y;
console.log(site(a), site(b), site(c), JSON.stringify(c));
b.x = 9; delete c.pv;
console.log(site(a), site(b), site(c), JSON.stringify(b), JSON.stringify(c));
let s = 0; for (let i = 0; i < 50; i++) s += site(a) + site(b) + (site(c) === undefined ? 100 : 0);
console.log(s);
