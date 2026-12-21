const first = Symbol("values");
const second = Symbol("values");
class Base {
    count = 3;
    get values() { return this.count; }
    get [first]() { return this.count + 10; }
    get [second]() { return this.count + 20; }
}
class Middle extends Base {}
class Leaf extends Middle {
    read() { return this.values; }
}
const leaf = new Leaf();
console.log(leaf.read(), leaf[first], leaf[second]);
Object.setPrototypeOf(Middle.prototype, new Proxy(Base.prototype, {
    get(target, key, receiver) {
        console.log("trap", key, receiver === leaf);
        return Reflect.get(target, key, receiver) + 1;
    },
}));
console.log(leaf.read());
