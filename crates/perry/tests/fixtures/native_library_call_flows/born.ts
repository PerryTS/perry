import { v, echo, take, keep, kept, h, num, arr, err, pj, fail } from "natx";

class Q { x = 1 }
const p = new Q();

async function main() {
  // A native promise settles with a native-born value: no program object.
  const a = await h(1);
  console.log("promise", typeof a, p.x);
  // A native-born value is no program object; a store into it stays there.
  const o: any = v(1);
  o.x = 5;
  console.log("value", typeof o, o.x, p.x, o === p);
  console.log("kind", o instanceof Q, Array.isArray(o), typeof num(1), num(1));
  // A function handed to native code is called with a native-born value.
  let sink: any = { y: 1 };
  const r = take((e: any) => { sink = e; return 7; });
  console.log("callback", r, typeof sink, sink.y);
  // Native code returns what it was handed.
  const k = { z: 3 };
  keep(k);
  const back = kept();
  back.z = 4;
  console.log("kept", back === k, k.z);
  const e2 = echo(p);
  e2.x = 9;
  console.log("echo", e2 === p, p.x);
  // A call of a value native code returned hands its arguments over.
  const f = echo((q: any) => { q.x = 11; return q; });
  f(p);
  console.log("call", p.x);
  // An await of a native-born value calls its own then.
  const o3: any = v(3);
  o3.then = (res: (x: number) => void) => { res(21); };
  const u = await o3;
  console.log("thenable", u);
  // A native-born Array and Error have the intrinsic prototypes: a method
  // or a setter the program put there is found through them.
  // (%Object.prototype% takes no new member in a compiled program.)
  (Array.prototype as any).tag = function (this: any[]) { return "array-method " + this.length; };
  const na: any = arr(0);
  console.log("array", Array.isArray(na), na.tag());
  delete (Array.prototype as any).tag;
  let marked = "";
  Object.defineProperty(Error.prototype, "mark", {
    set(this: Error, val: string) { marked = val + ":" + this.message; },
    configurable: true,
  });
  const ne: any = err(1);
  ne.mark = "set";
  delete (Error.prototype as any).mark;
  console.log("error", ne instanceof TypeError, ne.message, marked);
  // A Promise the library made and returned as a value.
  const np: any = pj(5);
  console.log("native-promise", np instanceof Promise, await np);
  // What native code throws is native-born: no program object.
  try {
    fail(2);
  } catch (e: any) {
    e.x = 3;
    console.log("throw", e instanceof RangeError, e.message, e.x, p.x);
  }
}
main();
