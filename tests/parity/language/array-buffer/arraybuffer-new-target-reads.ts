function NewTarget() {}
NewTarget.prototype = { kind: "custom" };
const buffer = Reflect.construct(ArrayBuffer, [8], NewTarget);
console.log(Object.getPrototypeOf(buffer) === NewTarget.prototype);
console.log(buffer.kind, buffer.byteLength, buffer.maxByteLength);
const getLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")!.get!;
console.log(getLength.call(buffer));

class Bytes extends ArrayBuffer {}
const bytes = new Bytes(5);
console.log(Object.getPrototypeOf(bytes) === Bytes.prototype, bytes.byteLength);

Object.defineProperty(NewTarget.prototype, "byteLength", {
  get() { return this === buffer ? 19 : -1; },
});
console.log(buffer.byteLength);
