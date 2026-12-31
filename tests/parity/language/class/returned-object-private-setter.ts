// A constructor that returns another object puts its private elements on it.
// The setter then runs with an object of another layout as `this`: it stores
// into that object.
class Returns { constructor(o?: any) { if (o) return o; } }
class S extends Returns {
  a = 1; b = 2; c = 3; d = 4; e = 5; f = 6; g = 7; h = 8; y: any = 9; m: any = new Map([["k", 1]]);
  #p: any = 10;
  set #v(x: any) { this.y = x; }
  set #w(x: any) { this.#p = x; }
  set #m(x: any) { this.m = x; }
  get #q() { return this.y; }
  set #q(x: any) { this.y = x; }
  static set(o: any, x: any) { o.#v = x; o.#w = x; }
  static map(o: any, x: any) { o.#m = x; }
  static ops(o: any) {
    const r: any[] = [o.#q++, ++o.#q, o.#q--, --o.#q, o.#q += 5, o.#q &&= 40, o.#q ||= 1, o.#q ??= 2];
    [o.#q] = [50]; r.push(o.y);
    ({ k: o.#q } = { k: 51 }); r.push(o.y);
    for (o.#q of [52, 53]) r.push(o.y);
    return r.join();
  }
  static p(o: any) { return o.#p; }
}
class Next {
  n1 = 11; n2 = 12; list = new Map([["n", 13]]); n4 = 14; n5 = 15; n6 = 16;
  get(k: string) { return this.list.get(k); }
  toString() { return [this.n1, this.n2, this.get("n"), this.n4, this.n5, this.n6].join(); }
}

const own: any = new S();
S.set(own, 1); S.map(own, new Map([["k", 2]]));
console.log("instance", own.y, S.p(own), own.m.get("k"), S.ops(own), own.y);

const victims: any[] = [], nexts: Next[] = [], literals: any[] = [];
for (let i = 0; i < 4; i++) {
  victims.push({ q: i }); nexts.push(new Next()); literals.push({ n1: 11, n2: 12, n3: 13, n4: 14 });
}
for (const v of victims) new S(v);
for (const v of victims) {
  S.set(v, 77);
  console.log("set", v.y, S.p(v));
  S.map(v, new Map([["k", 3]]));
  console.log("map", v.m.get("k"));
  console.log("ops", S.ops(v), v.y);
  S.set(v, "text"); S.map(v, null);
  console.log(JSON.stringify(v));
}
console.log(nexts.join(" "));
console.log(JSON.stringify(literals));

// A static setter runs on its class, also inside a subclass.
class T { static z = 1; static set #s(v: any) { this.z = v; } static put(v: any) { T.#s = v; return T.z; } }
console.log(T.put(5), T.z);
// A setter alone cannot be read, a getter alone cannot be written.
class U { set #only(v: any) {} get #ro() { return 1; } static up(o: any) { return o.#only++; } static w(o: any) { o.#ro = 1; } }
for (const f of [() => U.up(new U()), () => U.w(new U())]) try { f(); console.log("no error"); } catch (e: any) { console.log(e.name); }
