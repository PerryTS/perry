class Earlier { marker() { return 11; } }
class Only { marker() { return 73; } }
class Later { marker() { return 22; } }
const middle = [new Earlier()];
function choose(a, b, c) { return c; }
const make = choose.bind(null, new Earlier(), ...middle, new Only());
console.log(make(new Later()).marker());
