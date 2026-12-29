// Reflect.defineProperty returns the Boolean of [[DefineOwnProperty]] (ECMA-262 28.1.3 step 4),
// never its target; Object.defineProperty returns the target (20.1.2.4 step 6).
function part0() {
  const r: any = Reflect.defineProperty({}, "x", { value: 1 }); if (typeof r === "boolean") console.log("bool"); else console.log("not bool");
}
part0();
function part1() {
  const r: any = Reflect.defineProperty(new Proxy({}, {}), "x", { value: 1 });
  if (typeof r === "boolean") console.log("bool"); else console.log("not bool");
  if (typeof r === "object") console.log("obj"); else console.log("not obj");
  if (r === true) console.log("true"); else console.log("not true");
  const b: boolean = Reflect.defineProperty(new Proxy({}, {}), "y", { value: 1 }); console.log(b ? 1 : 0, !b, b && "yes");
  function d(p: any): boolean { return Reflect.defineProperty(p, "z", { value: 1 }); } console.log(d(new Proxy({}, {})) === true, d({}) === true);
}
part1();
function part2() {
  const fz: any = Object.freeze({});
  if (Reflect.defineProperty(fz, "x", { value: 1 })) console.log("defined"); else console.log("refused");
  const r: any = Reflect.defineProperty(fz, "y", { value: 1 });
  console.log(!r, r || "x", r && "y", r === false, r ? "T" : "F", r == null, String(r), r + 1, typeof r);
  if (!r) console.log("not r"); else console.log("r");
  function def(o: any, k: string): boolean { return Reflect.defineProperty(o, k, { value: 1 }); }
  const b: boolean = def(fz, "z"); console.log(b ? "yes" : "no", b === false, !b);
  let n = 0; for (const k of ["a", "b"]) { if (!Reflect.defineProperty(fz, k, { value: 1 })) n++; } console.log(n);
  const ok = Reflect.defineProperty({}, "q", { value: 1 }) && Reflect.defineProperty(fz, "q", { value: 1 }); console.log(ok);
  while (!Reflect.defineProperty(fz, "w", { value: 1 })) { console.log("loop once"); break; }
}
part2();
function part3() {
  const r: any = Object.defineProperty(new Proxy({}, {}), "x", { value: 1 }); console.log(typeof r, r.x);
}
part3();
