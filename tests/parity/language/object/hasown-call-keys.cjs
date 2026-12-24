function check(object, key) {
    return Object.prototype.hasOwnProperty.call(object, key);
}
const symbol = Symbol("key");
const other = Symbol("key");
const proto = { inherited: true, shadow: true, [other]: true };
const record = Object.create(proto);
record.shadow = undefined;
record[symbol] = undefined;
record["01"] = true;
record[0] = false;
console.log(check(record, "inherited"), check(record, "shadow"));
console.log(check(record, symbol), check(record, other));
console.log(check(record, "01"), check(record, "0"), check(record, -0), check(record, "1"));
delete record.shadow;
console.log(check(record, "shadow"));
record.shadow = false;
console.log(check(record, "shadow"));
const dict = Object.create(null);
dict.x = undefined;
console.log(check(dict, "x"), check(dict, "toString"));
class Example {
    constructor() { this.x = undefined; }
    method() {}
}
const instance = new Example();
console.log(check(instance, "x"), check(instance, "method"));
let traps = 0;
const proxy = new Proxy(record, {
    getOwnPropertyDescriptor(target, key) {
        traps++;
        return Object.getOwnPropertyDescriptor(target, key);
    },
});
console.log(check(proxy, symbol), check(proxy, "inherited"), traps);
const saved = Object.prototype.hasOwnProperty;
console.log(saved.call(record, symbol), saved.apply(record, ["inherited"]));
try { saved("x"); } catch (e) { console.log(e.name); }
