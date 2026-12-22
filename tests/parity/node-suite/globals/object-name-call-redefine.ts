class M { m() { return 1; } }
const b = new M();
let r: any = b;
try {
  r = (Object as any).name(b);
} catch (e) {
  console.log("before", e instanceof TypeError);
}
console.log("unchanged", r.m());
Object.defineProperty(Object, "name", {
  value: (arg: M) => { console.log("called", arg === b); return arg; },
  configurable: true,
});
r = (Object as any).name(b);
console.log("after", r === b, r.m());
