// Array.prototype.toLocaleString reached as a value: the spec walk on any
// receiver, with getters, element calls and their order observable.
const toLocale = Array.prototype.toLocaleString as any;

console.log(toLocale.call([1, 2]), toLocale.call({ length: 2, 0: 1, 1: 2 }), toLocale.call("ab"));
console.log(toLocale.call([]) === "", toLocale.call({}) === "", toLocale.call({ length: 3 }));
console.log([1, , null, undefined, { toLocaleString() { return "x"; } }].toLocaleString());
console.log(toLocale.call([1, , null, { toLocaleString() { return "x"; } }]));
console.log(toLocale.call([[1, 2], ["a"], true, 10n, Symbol("q")]));
console.log(toLocale.call([new Map(), () => 1, new Date(NaN)]).slice(0, 21));

const log: string[] = [];
const source: any = {
  get length() { log.push("length"); return 3; },
  get 0() { log.push("0"); return { toLocaleString(...args: any[]) { log.push("call 0 " + args.length + " " + args.join("|")); return { toString() { log.push("string 0"); return "zero"; } }; } }; },
  get 1() { log.push("1"); return null; },
  get 2() { log.push("2"); return { get toLocaleString() { log.push("method 2"); return () => "two"; } }; },
};
console.log(toLocale.call(source, "en-US", undefined));
console.log(log.join(", "));

function errorOf(run: () => unknown): string {
  try {
    return "returned " + String(run());
  } catch (e: any) {
    return e.name ?? String(e);
  }
}
console.log(errorOf(() => toLocale.call(null)), errorOf(() => toLocale.call(undefined)));
console.log(errorOf(() => toLocale.call([Object.create(null)])), errorOf(() => toLocale.call([{ toLocaleString: 1 }])));
console.log(errorOf(() => toLocale.call([{ toLocaleString() { return Symbol(); } }])));
console.log(errorOf(() => toLocale.call([{ toLocaleString() { throw new RangeError("stop"); } }])));

// The receiver shrinks under the walk: `length` was read once.
const shrinking: any[] = [{ toLocaleString() { shrinking.length = 1; return "first"; } }, 2, 3];
console.log(toLocale.call(shrinking));

// Each element's method allocates; the receiver and its later elements stay live.
const busy = Array.from({ length: 60 }, (_, i) => ({ id: "e" + i, toLocaleString() { const junk = []; for (let k = 0; k < 400; k++) junk.push({ k: "j" + k }); return this.id + junk.length; } }));
console.log(toLocale.call(busy).length, busy.toLocaleString().endsWith("e59400"));
const likeBusy: any = { length: 60 }; busy.forEach((b, i) => { likeBusy[i] = b; });
console.log(toLocale.call(likeBusy) === busy.toLocaleString());

console.log(toLocale.name, toLocale.length, Object.hasOwn(Array.prototype, "toLocaleString"));
Object.defineProperty(toLocale, "name", { value: "join" });
console.log(toLocale.call([{ toLocaleString() { return "own"; } }, 2], "en-US"));
let written = 0;
toLocale.call([{ toLocaleString() { written = 41; return ""; } }]);
console.log(written + 1);
