class Only { marker() { return 73; } }
function choose(a,b,c,d) { return c; }
function yes() { return new Only().marker(); }
function no() { return 11; }
function box(f) { return { f }; }
const earlier = box(no);
const selected = box(yes);
const later = box(no);
const result = choose(earlier, ...[earlier], selected, later);
console.log(result.f());
