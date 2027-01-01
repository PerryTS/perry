// The argument of `fill` is the first code that writes `Buffer.prototype`: the
// call runs the method that was read before it (ECMA-262 13.3.6.1).
const buffer: any = [Buffer.from([3, 1, 2])][process.argv.length - 2];
const replace = (name: string, value: any) => {
  Object.defineProperty(Buffer.prototype, name, { value: () => "late", configurable: true, writable: true });
  return value;
};
console.log([...buffer.fill(replace("fill", 7))].join(), buffer.fill(1));
console.log([...buffer.slice(replace("slice", 1))].join(), buffer.slice(1));
