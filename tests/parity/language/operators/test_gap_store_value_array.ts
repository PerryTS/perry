// The store can collect before returning, even when the receiver is typed as an array.
let sink: any[] = [];
let seen: any;
function churn() {
    for (let round = 0; round < 4; round++) {
        sink = [];
        for (let i = 0; i < 40000; i++) sink.push({ i, s: "x" + i });
    }
}
function make(n: number): any { return { n, tag: "value-" + n }; }
function check(label: string, result: any, n: number) {
    churn();
    console.log(label, result === seen, result.n === n, result.tag === "value-" + n);
}
const descriptor = { set(v: any) { churn(); seen = v; }, configurable: true };
Object.defineProperty(Array.prototype, "inherited", descriptor);
function dynamic(a: any[], k: any, n: number) { return (a[k] = make(n)); }
function stringKey(a: any[], k: string) { return (a[k] = make(2)); }
function numeric(a: any[], i: number, n: number) { return (a[i] = make(n)); }
function append(a: any[]) { return (a[a.length] = make(6)); }
function bounded(a: any[]) {
    let result: any;
    for (let i = 0; i < a.length; i++) result = (a[i] = make(7));
    return result;
}
function accessor(index: string): any[] {
    const a: any[] = [];
    Object.defineProperty(a, index, descriptor);
    return a;
}
check("inherited", dynamic([], "inherited", 1), 1);
check("string", stringKey(accessor("own"), "own"), 2);
const key = { toString() { churn(); return "converted"; } };
const keyed: any[] = [];
const converted = dynamic(keyed, key, 3);
seen = keyed["converted"];
check("object key", converted, 3);
check("numeric", numeric(accessor("0"), 0, 4), 4);
check("fractional", numeric(accessor("1.5"), 1.5, 5), 5);
const proxy = new Proxy([], { set(t, k, v) { churn(); seen = v; return true; } });
check("append", append(proxy), 6);
check("bounded", bounded(accessor("0")), 7);
const globalArray = accessor("0");
check("module", (globalArray[0] = make(8)), 8);
function capture(a: any[]) { return () => (a[0] = make(9)); }
check("capture", capture(accessor("0"))(), 9);
check("temporary", (accessor("0")[0] = make(10)), 10);
check("proxy", numeric(proxy, 0, 11), 11);
function length(a: any[]) {
    const v: any = { n: 12, tag: "value-12", valueOf() { churn(); seen = this; return 2; } };
    const r = (a.length = v);
    console.log("new length", a.length);
    return r;
}
check("length", length([]), 12);
const grown: any[] = [];
for (let i = 0; i < 3000; i++) {
    const value = (grown[grown.length] = make(i));
    if (value !== grown[i]) throw new Error("growth changed the assignment result");
}
console.log("growth", grown.length, grown[2999].n);
