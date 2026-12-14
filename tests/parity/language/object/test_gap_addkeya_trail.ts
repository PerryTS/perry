// R-HOLES-TRAIL: a fill past an absent optional key, in literal, class and
// function families; enumeration, JSON, spread and reflection after each.
function show(tag: string, o: any): void {
  const forin: string[] = [];
  for (const k in o) forin.push(k);
  console.log(tag, Object.keys(o).join(","), forin.join(","), JSON.stringify(o),
    Reflect.ownKeys(o).map(String).join(","), JSON.stringify({ ...o }),
    JSON.stringify(Object.assign({}, o)), "a" in o, "b" in o, o.c);
}

function lit(cond: number): any {
  const t: any = {};
  if (cond & 1) t.a = 1;
  if (cond & 2) t.b = 2;
  t.c = 3;
  if (cond & 4) t.d = 4;
  return t;
}
for (let i = 0; i < 8; i++) show("lit" + i, lit(i));

// skip two, fill last, then fill the skipped ones in both orders
for (let r = 0; r < 3; r++) {
  const t: any = {};
  t.d = 4;
  if (r === 1) { t.b = 2; t.a = 1; }
  if (r === 2) { t.a = 1; t.c = 3; t.b = 2; }
  show("last" + r, t);
}

class P {
  a: any; b: any; c: any;
  constructor(x: number) {
    this.a = x;
    if (x > 1) this.b = x + 1;
    this.c = x + 2;
  }
}
for (let i = 0; i < 4; i++) {
  const p: any = new P(i);
  if (i === 3) p.b = 9;
  show("cls" + i, p);
}

class Q {
  x = 1;
  y: number;
  constructor(y: number) {
    this.y = y;
    if (y > 0) (this as any).z = y;
    (this as any).w = 5;
  }
}
for (let i = 0; i < 3; i++) show("fld" + i, new Q(i));

function F(this: any, n: number) {
  this.a = n;
  if (n & 1) this.b = n;
  this.c = n;
  if (n & 2) this.d = n;
  this.e = n;
}
for (let i = 0; i < 4; i++) show("fn" + i, new (F as any)(i));

// delete and refill around a filled prefix
for (let r = 0; r < 3; r++) {
  const t: any = {};
  t.a = 1; t.b = 2;
  if (r === 0) delete t.a;
  if (r === 1) delete t.b;
  t.c = 3;
  if (r === 2) { delete t.c; t.a = 7; }
  t.b = 8;
  show("del" + r, t);
}

// many objects through the same sites (the sibling edges are reused)
const all: any[] = [];
for (let i = 0; i < 200; i++) all.push(lit(i & 7));
const counts: Record<string, number> = {};
for (const o of all) { const k = Object.keys(o).join(""); counts[k] = (counts[k] || 0) + 1; }
console.log(JSON.stringify(counts));
console.log(JSON.stringify(all.slice(0, 8)), JSON.stringify(structuredClone(all[5])));

// a constructor arm whose straight-line stores skip a family key (a, c with b
// between them in the family order): the store of c is past a hole, then b
// fills later and lists last
class R {
  constructor(x: number) {
    if (x > 1) {
      (this as any).a = x; (this as any).b = x + 1; (this as any).c = x + 2;
    } else {
      (this as any).a = x; (this as any).c = x + 2;
    }
  }
}
for (let i = 0; i < 4; i++) {
  const r: any = new R(i);
  if (i === 1) r.b = 9;
  show("skip" + i, r);
}
function G(this: any, n: number) {
  if (n > 1) { this.a = n; this.b = n; this.c = n; } else { this.a = n; this.c = n; }
}
for (let i = 0; i < 4; i++) {
  const g: any = new (G as any)(i);
  if (i === 0) g.b = 7;
  show("gskip" + i, g);
}

// plain `this` stores (the class template facts see them): the else arm
// stores c past the absent b; b fills later and lists last
class R7 {
  constructor(x: number) {
    if (x > 1) { this.a = x; this.b = x; this.c = x; } else { this.a = x; this.c = x; }
  }
}
class R6 {
  constructor(x: number) {
    this.a = x; if (x > 1) this.b = x; this.c = x; this.d = x;
  }
}
for (let i = 0; i < 4; i++) {
  const r7: any = new R7(i); if (i < 2) r7.b = 9; show("r7_" + i, r7);
  const r6: any = new R6(i); if (i < 2) r6.b = 9; show("r6_" + i, r6);
}

// the else arm stores c before a: c is added while a (position 0) is absent
class S1 {
  constructor(x: number) {
    if (x > 1) { this.a = x; this.c = x; } else { this.c = x; this.a = x; }
  }
}
// an object whose key list skips a hole, relinked to a class with the same keys
class Q3 {
  constructor(x: number) { this.a = x; this.b = x; this.c = x; }
}
for (let i = 0; i < 4; i++) {
  const s1: any = new S1(i); show("s1_" + i, s1);
  const q3: any = new Q3(i);
  const rq: any = new R7(i); Object.setPrototypeOf(rq, Q3.prototype); if (i < 2) rq.b = 9;
  show("rq_" + i + "_" + (q3.a === i), rq);
}
