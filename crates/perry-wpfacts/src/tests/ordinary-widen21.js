class Earlier { marker() { return 11; } }
class Only { marker() { return 73; } }
class Later { marker() { return 22; } }
function choose(a, b, c) { return c; }
console.log(choose(new Earlier(), ...[new Earlier()], new Only(), new Later()).marker());
