class Lit { probe() { return 5; } }
class Unused { probe() { return 6; } }
const source = {
    [Symbol.asyncIterator]() {
        let i = 0;
        return {
            async next() {
                i = i + 1;
                if (i > 1) return { done: true, value: undefined };
                return { done: false, value: new Lit() };
            },
        };
    },
};
async function run() {
    for await (const z of source) { z.probe(); }
}
run();
new Unused();
