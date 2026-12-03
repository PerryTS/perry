class Only { marker() { return 73; } }
function choose(a,b,c) { return c; }
function yes() { return new Only().marker(); }
const table = { yes };
const make = choose.bind(null, ...["yes", "yes", "yes"]);
console.log(table[make()]());
