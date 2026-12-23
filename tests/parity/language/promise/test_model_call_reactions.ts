function cleanup(x?: any) { console.log("finally", arguments.length, x === undefined); }
function reaction(x: any, y?: any) { console.log("reaction", arguments.length, x, y); return x; }
async function run() {
    const alias = reaction;
    const value = new Promise<any>(function(resolve, reject, extra) {
        console.log("executor", arguments.length, typeof reject, extra);
        resolve({then: function(r, j, tail) {
            console.log("thenable", arguments.length, typeof j, tail);
            r(7);
        }});
    });
    console.log(await value.then(alias).then(null).finally(cleanup));
    await Promise.reject(8).then(null, reaction);
    await Promise.reject(9).finally(cleanup).catch(alias);
    await Promise.resolve(10).finally(() => { throw 11; }).catch(alias);
}
run();
