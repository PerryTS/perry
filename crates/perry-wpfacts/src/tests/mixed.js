class Earlier { marker() { return 11; } }
class Only { marker() { return 73; } }
class Later { marker() { return 22; } }
function choose(a, b, c) { return c; }
const make = choose.bind(null, new Earlier(), ...[new Earlier()], new Only());
console.log(make(new Later()).marker());
