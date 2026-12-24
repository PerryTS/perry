// Math.max/min, String.fromCharCode reached through opaque callees (parameter,
// table, .call, .apply, Reflect.apply, bind) with arguments whose valueOf
// allocates enough to collect: every argument after the first must still be
// the object the caller passed when its own valueOf runs.
function show(label: string, v: any): void {
  console.log(label, Object.is(v, -0) ? "-0" : String(v));
}
const log: string[] = [];
function obj(n: number, tag: string): any {
  return {
    tag,
    valueOf() {
      log.push(tag);
      let junk: any[] = [];
      for (let i = 0; i < 20000; i++) junk.push({ i, s: "x" + i, t: tag });
      return n;
    },
  };
}
function viaParam(f: any, a: any, b: any, c: any): any {
  return f(a, b, c);
}
const tbl: any[] = [Math.max, Math.min, String.fromCharCode];
function pick(i: number): any {
  return tbl[i];
}
for (let round = 0; round < 3; round++) {
  show("param max", viaParam(Math.max, obj(3, "a"), obj(9, "b"), obj(4, "c")));
  show("param min", viaParam(Math.min, obj(3, "d"), obj(-9, "e"), obj(4, "f")));
  show("table max", pick(0)(obj(1, "g"), obj(7, "h"), obj(2, "i"), obj(6, "j")));
  show("table min", pick(1)(obj(8, "k"), obj(7, "l"), obj(-1, "m")));
  show("call max", Math.max.call(null, obj(2, "n"), obj(11, "o"), obj(5, "p")));
  show("apply max", Math.max.apply(null, [obj(2, "q"), obj(12, "r"), obj(5, "s")]));
  show("reflect min", Reflect.apply(Math.min, null, [obj(2, "t"), obj(-12, "u"), obj(5, "v")]));
  show("bind max", Math.max.bind(null, obj(1, "w"))(obj(13, "x"), obj(3, "y")));
  show("table chars", pick(2)(obj(72, "A"), obj(105, "B"), obj(33, "C")));
  console.log(log.join(""));
  log.length = 0;
}
