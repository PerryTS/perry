// A user toString/valueOf/@@toPrimitive that throws, caught 260 times, must
// not use up the conversion recursion bound: later conversions still call
// the user method.
function loop(label: string, make: (i: number) => any, convert: (o: any) => any): void {
  let wrong = 0;
  for (let i = 0; i < 260; i++) {
    try {
      convert(make(i));
      wrong++;
    } catch (e: any) {
      if (e.message !== "mine " + i) wrong++;
    }
  }
  console.log(label, "wrong", wrong);
}

loop("object toString", (i) => ({ toString() { throw new Error("mine " + i); } }), (o) => String(o));
console.log("object after:", String({ toString() { return "fine"; } } as any));

loop("object valueOf", (i) => ({ valueOf() { throw new Error("mine " + i); } }), (o) => o + 1);
console.log("valueOf after:", ({ valueOf() { return 41; } } as any) + 1);

loop("object @@toPrimitive", (i) => ({ [Symbol.toPrimitive]() { throw new Error("mine " + i); } }), (o) => `${o}`);
console.log("@@toPrimitive after:", `${{ [Symbol.toPrimitive]() { return "tp"; } } as any}`);

loop("date toString", (i) => { const d: any = new Date(0); d.toString = () => { throw new Error("mine " + i); }; return d; }, (o) => String(o));
const d: any = new Date(0);
d.toString = () => "date fine";
console.log("date after:", String(d));

loop("function toString", (i) => { const f: any = function () {}; f.toString = () => { throw new Error("mine " + i); }; return f; }, (o) => String(o));
const f: any = function () {};
f.toString = () => "fn fine";
console.log("function after:", String(f));

loop("regexp toString", (i) => { const r: any = /x/; r.toString = () => { throw new Error("mine " + i); }; return r; }, (o) => String(o));
const r: any = /x/;
r.toString = () => "re fine";
console.log("regexp after:", String(r));

// The recursion bound itself still holds: a toString that coerces this.
const self: any = { toString() { return "" + this; } };
try { String(self); } catch {}
console.log("self-coercion done");
