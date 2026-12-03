class Plain { probe() { return 7; } }
class Settled { probe() { return 8; } }
class Unused { probe() { return 9; } }
async function run(items: any) {
    for await (const w of items) { w.probe(); }
}
run([new Plain(), Promise.resolve(new Settled())]);
new Unused();
