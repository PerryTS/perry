// Whether a `switch` clause runs on into the next one, in every form of
// function (ECMA-262 14.12.2, 14.2.2, 14.13.4, 14.15.3). Each clause leaves a
// value of its own class, so a wrong answer shows in what `p` reads.
class A { p = 1; }
class B { p = 'two'; }
class C { p = [3]; }
let calls = 0;
function fail(q: number): void { calls++; if (q > 1) throw new Error('q' + q); }

const expression = function (t: string, q: number): any {
  let r: any = new A();
  switch (t) {
    case 'call': { fail(q); r = new B(); }
    case 'after-call': { r = { p: r.p + '|' }; break; }
    case 'caught': try { fail(q); return r; } catch (e) { r = new B(); }
    case 'after-caught': r = { p: r.p + '!' }; break;
    case 'both': if (q > 1) { return new B(); } else { throw new C(); }
    default: r = new C();
  }
  return r;
};

const arrow = (t: string, q: number): any => {
  let r: any = new A();
  outer: switch (t) {
    case 'label-own': inner: { if (q > 1) break inner; return new B(); }
    case 'after-label': r = { p: r.p + '-' }; break;
    case 'label-outer': { { if (q > 0) break outer; } r = new B(); }
    case 'after-outer': r = new C(); break;
    case 'nested': switch (q) { case 1: break; default: return new B(); }
    case 'after-nested': r = { p: [r.p] };
  }
  return r;
};

const object = {
  method(t: string, q: number): any {
    let r: any = new A();
    for (let i = 0; i < 2; i++) {
      switch (t) {
        case 'continue': { if (i < q) continue; r = new B(); }
        case 'after-continue': r = { p: r.p + '+' + i }; break;
        case 'finally-wins': try { return new B(); } finally { if (q > 1) break; }
        case 'finally-falls': try { r = new B(); } finally { calls++; }
        case 'after-finally': r = { p: r.p + '*' }; continue;
        case 'loop': for (;;) { if (q++ > 2) break; }
        case 'after-loop': r = { p: r.p + '#' }; break;
        case 'endless': for (;;) { if (q++ > 2) return new C(); }
        default: r = new B();
      }
    }
    return r;
  },
  get kind(): any {
    switch (calls % 2) { case 0: { return new A(); } default: { return new B(); } }
  },
};

const generator = function* (t: string): any {
  let r: any = new A();
  switch (t) {
    case 'yield': { const got: any = yield r; r = got ?? new B(); }
    case 'after-yield': yield { p: r.p + '~' }; break;
    case 'return': { return new C(); }
    case 'yield-return': { yield new B(); return r; }
    default: yield new C();
  }
  return r;
};

class Made {
  p: any = 0;
  constructor(t: string) {
    switch (t) {
      case 'leave': { this.p = new A().p; return; }
      case 'fall': { this.p = new B().p; }
      default: this.p = [this.p];
    }
  }
}

function show(name: string, run: () => any): void {
  try { console.log(name, JSON.stringify(run().p)); } catch (e: any) { console.log(name, 'threw', e.message ?? JSON.stringify(e.p)); }
}
for (const q of [1, 2]) {
  for (const t of ['call', 'after-call', 'caught', 'after-caught', 'both', 'other']) show(`expression ${t} ${q}`, () => expression(t, q));
  for (const t of ['label-own', 'after-label', 'label-outer', 'after-outer', 'nested', 'after-nested', 'other']) show(`arrow ${t} ${q}`, () => arrow(t, q));
  for (const t of ['continue', 'after-continue', 'finally-wins', 'finally-falls', 'after-finally', 'loop', 'after-loop', 'endless', 'other']) show(`method ${t} ${q}`, () => object.method(t, q));
}
for (const t of ['yield', 'after-yield', 'return', 'yield-return', 'other']) {
  const it = generator(t);
  const seen: string[] = [];
  for (let step = it.next(); ; step = it.next(seen.length > 1 ? new C() : undefined)) {
    seen.push(JSON.stringify(step.value?.p) + (step.done ? '.' : ''));
    if (step.done) break;
  }
  console.log('generator', t, seen.join(' '));
}
for (const t of ['leave', 'fall', 'other']) show(`constructor ${t}`, () => new Made(t));
show('getter', () => object.kind);
calls++;
show('getter', () => object.kind);
