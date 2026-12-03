class Only { marker() { return 73; } }
function choose(a,b,c,d) { return c; }
function box(k) { return { k }; }
function yes() { return new Only().marker(); }
function no() { return 11; }
const table = { yes, no };
const earlier = box("no");
const selected = box("yes");
const later = box("no");
const key = choose(earlier, ...[earlier], selected, later).k;
console.log(table[key]());
