// A binding declared with a function type can hold any value at run time.
// Every form of call checks the value and throws a catchable TypeError.
type F = (x: number) => number;
const parse = (text: string): any => JSON.parse('{"v":' + text + "}").v;
const texts = ['""', '"a"', '"abcde"', '"abcdefgh"', "5", "1.1", "-2.5e-310", "true", "null", "{}", "[1]"];

let moduleLet: F;
class Holder {
  fn: F;
  constructor(fn: F) { this.fn = fn; }
  viaLocal() { const f = this.fn; return f(1); }
  viaField() { return this.fn(1); }
}
class Runner {
  run(cb: F) { let s = 0; for (let i = 0; i < 3; i++) s += cb(i); return s; }
  runAlias(cb: (a: number[], i: number) => number, a: number[]) {
    const f = cb;
    let s = 0;
    for (let i = 0; i < a.length; i++) s += f(a, i);
    return s;
  }
}
const forms: Record<string, (v: any) => any> = {
  parameter: (v) => { function f(cb: F) { return cb(1); } return f(v); },
  loop: (v) => { function f(cb: F) { let s = 0; for (let i = 0; i < 3; i++) s += cb(i); return s; } return f(v); },
  local: (v) => { const cb: F = v; return cb(1); },
  reassigned: (v) => { let cb: F = (x) => x; if (texts.length > 0) cb = v; return cb(1); },
  module: (v) => { moduleLet = v; return moduleLet(1); },
  captured: (v) => { function f(cb: F) { return () => cb(1); } return f(v)(); },
  destructured: (v) => { function f({ cb }: { cb: F }) { return cb(1); } return f({ cb: v }); },
  forOf: (v) => { const all: F[] = [v]; let s = 0; for (const cb of all) s += cb(1); return s; },
  wide: (v) => {
    function f(cb: (...a: number[]) => number) { return cb(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17); }
    return f(v);
  },
  spread: (v) => { function f(cb: (...a: number[]) => number) { const a = [1, 2]; return cb(...a); } return f(v); },
  tagged: (v) => { function f(cb: (s: any, ...a: any[]) => any) { return cb`x${1}`; } return f(v); },
  generator: (v) => { function* f(cb: F) { yield cb(1); } return [...f(v)]; },
  fieldLocal: (v) => new Holder(v).viaLocal(),
  field: (v) => new Holder(v).viaField(),
  method: (v) => new Runner().run(v),
  methodAlias: (v) => new Runner().runAlias(v, [1, 2]),
};

for (const name of Object.keys(forms)) {
  for (const text of texts) {
    try {
      console.log(name, text, "returned", forms[name](parse(text)));
    } catch (e: any) {
      console.log(name, text, e instanceof TypeError);
    }
  }
}
function optional(cb?: F) { return cb?.(1); }
for (const text of texts) {
  try {
    console.log("optional", text, optional(parse(text)));
  } catch (e: any) {
    console.log("optional", text, e instanceof TypeError);
  }
}
console.log(forms.parameter((x: number) => x + 1), forms.loop((x: number) => x), forms.method(new Proxy((x: number) => x, {})));
