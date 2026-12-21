declare function host_object(): any;
declare function host_function(): any;
declare function host_date(): any;
declare function host_circular(): any;
declare function host_bare(): any;
declare function host_show(value: any): string;
declare function host_later(value: any, ms: number): any;
declare function host_rejects(kind: string): any;

const h = host_object();
console.log(String(h), `${h}`, "" + h, String(host_date()));
try {
    console.log(String(host_bare()));
} catch (error: any) {
    console.log("bare", error instanceof TypeError);
}

console.log(JSON.stringify(h), JSON.stringify(host_function()));
console.log(JSON.stringify({ a: 1, h, f: host_function() }), JSON.stringify([h, host_function()]));
console.log(JSON.stringify({ inner: h }, null, 2));
console.log(JSON.stringify({ h }, (key, value) => (key === "x" ? value + 1 : value)));
console.log(JSON.stringify({ h, skipped: 1 }, ["h", "x"]));
console.log(host_show({ nested: [h] }));
for (const attempt of [() => JSON.stringify(host_circular()), () => host_show({ c: host_circular() })]) {
    try {
        console.log(attempt());
    } catch (error: any) {
        console.log("circular", error instanceof TypeError);
    }
}

async function main() {
    let ticks = 0;
    const timer = setInterval(() => ticks++, 5);
    const text = await host_later("resolved", 60);
    clearInterval(timer);
    console.log(typeof text, text, ticks > 2);
    const [object, plain, own] = await Promise.all([host_later(h, 10), h, Promise.resolve(3)]);
    console.log(object === h, plain === h, own);
    for (const kind of ["type", "plain", "bigint"]) {
        try {
            await host_rejects(kind);
        } catch (error: any) {
            console.log(kind, error instanceof TypeError, error instanceof Error ? error.message : error);
        }
    }
}
main().then(() => console.log("done"));
console.log("top", await host_later("level", 20));
