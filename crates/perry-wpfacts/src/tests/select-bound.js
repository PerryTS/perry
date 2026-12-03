class Only { marker() { return 73; } }
function choose(a, b, c) { return c; }
function yes() { return new Only().marker(); }
function no() { return 11; }
const table = { yes, no };
const make = choose.bind(null, ...["yes", "yes", "yes"]);
function other() { return "no"; }
function select(a, b, c, d) { return c; }
const selected = select(other, ...[other], make, other);
console.log(table[selected()]());
