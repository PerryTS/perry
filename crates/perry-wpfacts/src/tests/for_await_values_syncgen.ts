class Plain { probe() { return 10; } }
class Settled { probe() { return 11; } }
class Unused { probe() { return 12; } }
function* gen() { yield new Plain(); yield Promise.resolve(new Settled()); }
async function run() {
    for await (const v of gen()) { v.probe(); }
}
run();
new Unused();
