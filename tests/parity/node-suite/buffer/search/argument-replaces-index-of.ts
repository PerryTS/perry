// The argument of a search is the first code that writes `Buffer.prototype`: the
// call runs the method that was read before it (ECMA-262 13.3.6.1).
const buffer: any = [Buffer.from([3, 1, 2])][process.argv.length - 2];
const replace = (name: string, value: any) => {
  Object.defineProperty(Buffer.prototype, name, { value: () => "late", configurable: true, writable: true });
  return value;
};
console.log(buffer.indexOf(replace("indexOf", 1)), buffer.indexOf(1));
console.log(buffer.lastIndexOf(replace("lastIndexOf", 1)), buffer.lastIndexOf(1));
console.log(buffer.includes(replace("includes", 1)), buffer.includes(1));
