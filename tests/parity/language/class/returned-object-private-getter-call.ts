// A constructor that returns another object puts its private elements on it.
// A private getter whose value is called then runs with an object of another
// layout as `this`: it reads and writes that object.
class Returns { constructor(o?: any) { if (o) return o; } }
let runs = 0;
class S extends Returns {
  a = 1; b = 2; c = 3; d = 4; e = 5; f = 6; g = 7; h = 8; y: any = 9;
  get #r(): any { runs++; const v = this.y; return () => v; }
  get #w(): any { runs++; this.y = 70; return function (this: any, ...a: any[]) { return [a.length, this.y].join(":"); }; }
  get #t(): any { runs++; return function (this: any) { this.y = 71; return this.y; }; }
  get #m(): any { runs++; return this.y === 9 ? S.one : S.two; }
  #f: any = function (this: any) { this.y = 72; return this.y; };
  static one() { return "one"; }
  static two() { return "two"; }
  static all(o: any): any[] {
    return [
      o.#r(), o?.#r(), o.#m(), o.#w(), o.#r(), o.#m(), o?.#w(1), (o.#w)(), o.#w(...[1, 2, 3]), o.#w`a${1}`,
      o.#t(), o?.#t(), (o.#t)(), o.#t(...[]), o.#t``, o.#f(), o?.#f(), (o.#r)(), o.#r(...[]), o.#r``,
    ];
  }
}
// The optional call `o.#g?.()` alone.
class Opt extends Returns {
  a = 1; b = 2; c = 3; d = 4; e = 5; f = 6; g = 7; h = 8; y: any = 9;
  get #r(): any { runs++; const v = this.y; return () => v; }
  get #w(): any { runs++; this.y = 70; return function (this: any) { return this.y; }; }
  static all(o: any): any[] { return [o.#r?.(), o.#w?.(), o?.#r?.()]; }
}

for (const C of [S, Opt] as any[]) {
  runs = 0;
  const own: any = new C();
  console.log("instance", C.all(own).join(), own.y, runs);
  const victims: any[] = [], nexts: any[] = [];
  for (let i = 0; i < 4; i++) { victims.push({ q: i }); nexts.push({ n1: 11, n2: 12, n3: 13, n4: 14 }); }
  for (const v of victims) new C(v);
  for (const v of victims) {
    runs = 0;
    console.log("returned", C.all(v).map(String).join(), v.y, runs, JSON.stringify(v));
  }
  console.log(JSON.stringify(nexts));
  // No brand: the call throws before the getter runs.
  runs = 0;
  for (const o of [{}, 1]) try { C.all(o); console.log("no error"); } catch (e: any) { console.log(e.name, runs); }
}
