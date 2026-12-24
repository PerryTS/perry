// The constructor appends each pair of its argument as it reads it. A pair that
// user code adds to the instance meanwhile stays in the list.
let self: any;
class Params extends URLSearchParams {
  get [Symbol.iterator](): any { self = this; return function* () { yield ["never", "0"]; }; }
}
const text = () => URLSearchParams.prototype.toString.call(self);

const source: any = new URLSearchParams("a=1");
Object.defineProperty(source, Symbol.iterator, {
  value: function* () {
    self.append("mid", "1");
    yield ["b", "2"];
    console.log("after one pair:", text());
    self.append("mid", "2");
    yield ["c", "3"];
  },
});
new Params(source);
console.log("params:", text());

// The values of a record are read one by one too.
const late = (value: string) => ({ toString() { self.append("late", value); return value; } });
new Params({ x: "1", y: late("2"), z: "3" } as any);
console.log("record:", text());
new Params([["a", "1"], ["b", late("2")], ["c", "3"]] as any);
console.log("pairs:", text());

// A throw leaves what was read.
const broken: any = new URLSearchParams("a=1");
Object.defineProperty(broken, Symbol.iterator, { value: function* () { yield ["kept", "1"]; throw new Error("stop"); } });
try { new Params(broken); } catch (error: any) { console.log(error.message, text()); }

// A list copied from another URLSearchParams replaces what is there, as in Node.
console.log(new URLSearchParams(new URLSearchParams("p=1&q=2")).toString());
console.log(new URLSearchParams([["a", "1"], new Set(["b", "2"])] as any).toString(), new URLSearchParams({ r: "1", s: "2" }).toString());
