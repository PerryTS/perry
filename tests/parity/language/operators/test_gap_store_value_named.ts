// Compare the assignment result with the value observed by a collecting setter.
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
class Base {
    static set own(v: any) { churn(); seen = v; }
    set field(v: any) { churn(); seen = v; }
}
class Derived extends Base {
    write() { return (super.field = make(1)); }
    #item: any;
    privateStore() { return (this.#item = make(2)); }
    static #secret: any;
    static write() { return (this.#secret = make(3)); }
}
check("super", new Derived().write(), 1);
const instance = new Derived();
const p = instance.privateStore();
console.log("private", p.n, Derived.write().n);
check("static setter", (Base.own = make(4)), 4);
function field(o: Base) { return (o.field = make(5)); }
check("class setter", field(instance), 5);
const desc = { set(v: any) { churn(); seen = v; }, configurable: true };
class Detached { static x: any = 0; }
Object.defineProperty(Detached, "x", desc);
check("detached", (Detached.x = make(6)), 6);
function computed(t: any, k: any, n: number) { return (t[k] = make(n)); }
Object.defineProperty(Map.prototype, "item", desc);
check("map", computed(new Map(), "item", 7), 7);
const sym = Symbol("item");
Object.defineProperty(Base, sym, desc);
check("class symbol", computed(Base, sym, 8), 8);
const obj: any = { set item(v: any) { churn(); seen = v; } };
check("logical", (obj.item ||= make(9)), 9);
check("nullish", (obj.item ??= make(10)), 10);
check("named", (obj.item = make(11)), 11);
const source = [make(12)];
const unpacked = ([obj.item] = source);
console.log("destructure", unpacked === source, seen === source[0]);
const counter: any = {
    get value() { return 9007199254740993n; },
    set value(v: any) { churn(); seen = v; }
};
console.log("prefix", ++counter.value === 9007199254740994n);
console.log("postfix", counter["value"]++ === 9007199254740993n);
console.log("compound", (counter.value += 2n) === 9007199254740995n);
const proxy = new Proxy({}, { set(t, k, v) { churn(); seen = v; return true; } });
check("proxy", computed(proxy, "value", 13), 13);
const name = "storeValueGlobal";
Object.defineProperty(globalThis, name, desc);
check("global key", (globalThis[name] = make(14)), 14);
const env: any = { n: 15, tag: "value-15", toString() { churn(); seen = this; return "yes"; } };
check("env", (process.env.PERRY_STORE_VALUE_TEST = env), 15);
delete process.env.PERRY_STORE_VALUE_TEST;
const view = new Int16Array(1);
const typedValue: any = { n: 16, tag: "value-16", valueOf() { churn(); seen = this; return 3; } };
check("typed conversion", (view[0] = typedValue), 16);
console.log("typed element", view[0]);
const slot = Symbol("slot");
Object.defineProperty(view, slot, desc);
check("typed symbol", computed(view, slot, 17), 17);
const proto = { set item(v: any) { churn(); seen = v; } };
const home = { __proto__: proto, put() { return (super.item = make(18)); } };
check("object super", home.put(), 18);
const fieldKey: any = { toString() { churn(); return "field"; } };
function classComputed(c: Base, k: any) { return (c[k] = make(19)); }
check("polymorphic", classComputed(instance, fieldKey), 19);
const data: any = { n: 20, tag: "value-20" };
const record = { ["key"]: data };
console.log("computed literal", record.key === data);
function assignKey(a: any, k: any) { return (a[k] = make(21)); }
const target: any = {};
const result = assignKey(target, { toString() { churn(); return "newKey"; } });
seen = target.newKey;
check("object key", result, 21);
