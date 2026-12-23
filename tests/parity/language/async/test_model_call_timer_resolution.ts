// Empty resolver, last actual, direct + native calls to the same body.
async function run() {
    const x = await new Promise<any>(r => setTimeout(r, 1));
    console.log(x === undefined);
    const a = await new Promise<any>(r => setTimeout(r, 1, {tag: 7}));
    console.log(a.tag);
    await new Promise<void>(r => {
        function f(x = 9, ...tail: any[]) {
            console.log(x, arguments.length, tail.length);
            r();
        }
        f(3, 4);
        setImmediate(f);
    });
}
run();
