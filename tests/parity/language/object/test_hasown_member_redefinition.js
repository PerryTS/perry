function read(receiver) { return receiver.hasOwnProperty; }
const proto = { first: 1, second: 2, third: 3, hasOwnProperty: 45 };
const child = Object.create(proto);
child.label = 17;
console.log(read(proto), read(child));
Object.defineProperty(proto, "hasOwnProperty", {
    configurable: true,
    get() { return this.label; }
});
console.log(read(proto), read(child));
delete proto.hasOwnProperty;
console.log(typeof read(proto), typeof read(child));
proto.hasOwnProperty = 99;
console.log(read(proto), read(child));
