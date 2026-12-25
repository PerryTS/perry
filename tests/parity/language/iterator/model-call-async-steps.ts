function iter() {
    return {
        [Symbol.asyncIterator]() { console.log("async", arguments.length); return this; },
        next(v?: any) {
            console.log("next", arguments.length, v);
            return Promise.resolve({done:false, value:3});
        },
        return(v?: any) {
            console.log("return", arguments.length, v);
            return Promise.resolve({done:true});
        }
    };
}
async function run() { for await (const x of iter()) { console.log(x); break; } }
run();
