class Only { marker() { return 73; } }
function choose(a, b, c) { return c; }
const make = choose.bind(null, ...[1, 2, new Only()]);
console.log(make().marker());
