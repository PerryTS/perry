// The first store through a view kind links its prototype, which allocates.
// The setter past it gets the value and receiver as they are after that.
const log: any[] = [];
Object.defineProperty(Object.getPrototypeOf(Int8Array.prototype), "named", {
  set(this: any, v: any) { log.push([this, v]); }, configurable: true,
});
function store(view: any, n: number) {
  const receiver: any = { id: n }, value: any = { n, tag: "v" + n };
  const ok = Reflect.set(view, "named", value, receiver);
  const [self, seen] = log.pop();
  console.log(n, ok, self === receiver, self.id === n, seen === value, seen.n === n, seen.tag);
}
store(new Uint8Array(2), 1);
store(new Uint8ClampedArray(2), 2);
store(new Int16Array(2), 3);
store(new Uint16Array(2), 4);
store(new Int32Array(2), 5);
store(new Uint32Array(2), 6);
store(new Float32Array(2), 7);
store(new Float64Array(2), 8);
store(new BigInt64Array(2), 9);
store(new BigUint64Array(2), 10);
function missing(..._x: any[]) {
  const args: any = arguments, value: any = { n: 12 };
  const r = (args[40] = value);
  console.log(args[40] === value, args[40].n, r === value, args.length);
}
missing(1);
