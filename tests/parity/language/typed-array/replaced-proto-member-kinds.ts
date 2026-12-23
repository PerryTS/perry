// %TypedArray%.prototype is shared by every element kind and takes the program's
// member, as in node: a call on an Int16Array runs the replacement, through a
// typed and through an `any` receiver, before and after the array is born.
const TA: any = Object.getPrototypeOf(Int16Array.prototype);
const early = new Int16Array(3);
const { fill, at } = TA;
let calls = 0;
TA.fill = function (this: any, v: number) { calls++; return fill.call(this, v + 1); };
Object.defineProperty(TA, "at", { value: function (this: any, i: number) { calls++; return "at " + at.call(this, i); }, writable: true, configurable: true });
function typed(o: Int16Array) { return o.fill(2).join(); }
const late = new Int16Array(3);
const loose: any = new Int16Array(3);
const list = [new Int16Array(2)];
console.log(early.fill(1).join(), late.fill(2).join(), loose.fill(3).join(), list[0].fill(4).join(), typed(late));
console.log(early.at(0), late.at(-1), loose.at(1));
console.log(new Float64Array(2).fill(0.5).join(), new Int32Array(2).fill(7).join());
console.log(calls, TA.fill === fill, TA.at === at);
const kept = Object.getOwnPropertyDescriptor(TA, "fill")!;
console.log(delete TA.fill, "fill" in loose, typeof loose.fill);
Object.defineProperty(TA, "fill", { ...kept, value: fill });
TA.at = at;
console.log(early.fill(1).join(), loose.fill(3).join(), late.at(-1), calls);
