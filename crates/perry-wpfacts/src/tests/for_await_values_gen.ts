class Yielded { probe() { return 1; } }
class Unused { probe() { return 3; } }
async function* gen() { await null; yield new Yielded(); }
async function run() {
    for await (const x of gen()) { x.probe(); }
}
run();
new Unused();
