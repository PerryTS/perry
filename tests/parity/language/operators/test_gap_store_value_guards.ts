// A typed store may go through the ordinary setter when its guards miss.
let seen: any;
let sink: any[] = [];
function churn() {
    for (let round = 0; round < 4; round++) {
        sink = [];
        for (let i = 0; i < 40000; i++) sink.push({ i, s: "x" + i });
    }
}
function make(n: number): any { return { n, tag: "value-" + n }; }
function check(label: string, value: any, n: number) {
    churn();
    console.log(label, value === seen, value.n === n, value.tag === "value-" + n);
}
const desc = { set(v: any) { churn(); seen = v; }, configurable: true };
const obj: any = {};
Object.defineProperty(obj, "length", desc);
Object.defineProperty(obj, "count", desc);
Object.defineProperty(obj, "0", desc);
function lengthStore(a: any[]) { return (a.length = make(1)); }
function elementStore(a: any[], k: number) { return (a[k] = make(2)); }
check("length miss", lengthStore(obj), 1);
check("element miss", elementStore(obj, 0), 2);
class Counter { count: number = 1; }
function increment(c: Counter) { return (c.count = c.count + 1); }
function write(c: Counter) { return (c.count = make(3)); }
const counter = new Counter();
console.log("count", increment(counter), counter.count);
check("field miss", write(obj), 3);
function record() {
    const pair = { x: 1, y: 2 };
    const first = (pair.x = make(4));
    seen = pair.x;
    check("record", first, 4);
    Object.defineProperty(pair, "y", desc);
    check("materialized", (pair.y = make(5)), 5);
}
record();
const sym = Symbol("key");
Object.defineProperty(obj, sym, desc);
function symbolStore(t: Counter, k: any) { return (t[k] = make(6)); }
check("symbol", symbolStore(obj, sym), 6);
const envKey = "PERRY_STORE_VALUE_COMPUTED";
const env: any = { n: 7, tag: "value-7", toString() { churn(); seen = this; return "yes"; } };
check("computed env", (process.env[envKey] = env), 7);
delete process.env[envKey];
