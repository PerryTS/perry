declare function host_keep(fn: (n: number) => number): void;
declare function host_once(fn: (value: string) => void): void;

const sleep = (ms: number) => new Promise<void>(resolve => setTimeout(resolve, ms));

let last = 0;
host_keep((n: number) => {
    last = n;
    Promise.resolve().then(() => console.log("microtask " + n));
    setTimeout(() => console.log("timer " + n), 5);
    return n * 2;
});

// The page calls in while the main body is suspended, first with a timer that never
// comes due and then with nothing but the page to settle the promise.
await Promise.race([sleep(1e9), new Promise<void>(async resolve => {
    while (last === 0) await sleep(5);
    resolve();
})]);
console.log("resumed after " + last);
console.log(await new Promise<string>(resolve => host_once(resolve)));
