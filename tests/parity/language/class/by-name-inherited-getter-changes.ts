class Base {
    count = 3;
    get values() { return this.count; }
    read() { return this.values; }
}
class Middle extends Base {}
class Leaf extends Middle {}
class Special extends Middle {
    get values() { return this.count + 10; }
}

const one = new Leaf();
const two = new Special();
two.count = 5;
function readBoth() {
    console.log(one.read(), two.read());
}
readBoth();
Object.defineProperty(Base.prototype, "values", {
    configurable: true,
    get() { return this.count + 1; },
});
readBoth();
Object.defineProperty(Middle.prototype, "values", { configurable: true, value: 42 });
readBoth();
delete (Middle.prototype as any).values;
readBoth();
Object.defineProperty(one, "values", { value: 99 });
readBoth();
