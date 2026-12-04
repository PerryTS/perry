class Earlier { marker() { return 11; } }
class Only { marker() { return 73; } }
class Later { marker() { return 22; } }
function choose(a, b, c) { return c; }
function select(a, b, c, d) { return c; }
const selected = select(new Earlier(), ...[new Earlier()], new Only(), new Later());
const make = choose.bind(null, ...[1, 2, selected]);
console.log(make().marker());
