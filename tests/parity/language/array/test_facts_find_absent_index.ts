// find / findIndex / findLast / findLastIndex read each index with Get and no
// HasProperty test (ECMA-262 23.1.3.9-12): the predicate gets `undefined` for
// an index that is absent when the Get runs, a hole or one the Array lost
// after the call read its length. The whole-program facts must not call the
// predicate's parameter a Number there.
function say(label: string, ...vs: any[]): void {
  console.log(label, vs.map((v) => (Number.isNaN(v) ? "NaN" : String(v))).join(" "));
}
function kinds(run: (cb: (v: any) => boolean) => any): string {
  const seen: any[] = [];
  const r = run((v) => {
    seen.push(v === undefined ? "u" : v + 1);
    return false;
  });
  return seen.join(",") + " -> " + r;
}

const like: any = { length: 3, 0: 1, 2: 3 };
say("like", kinds((cb) => Array.prototype.findIndex.call(like, cb)));
const sized: number[] = new Array(3);
sized[0] = 1;
sized[2] = 3;
say("sized find", kinds((cb) => sized.find(cb)));
say("sized findIndex", kinds((cb) => sized.findIndex(cb)));
say("sized findLast", kinds((cb) => (sized as any).findLast(cb)));
say("sized findLastIndex", kinds((cb) => (sized as any).findLastIndex(cb)));
const raised = [1, 3];
raised.length = 3;
say("raised", kinds((cb) => raised.findIndex(cb)));
const past: number[] = [];
past[2] = 3;
say("past", kinds((cb) => past.findIndex(cb)));

// Shortened while the call runs, directly and through an alias.
const cut = [1, 2, 3];
say("cut", cut.findIndex((v: any) => { cut.length = 1; return v === undefined; }));
const popped = [1, 2, 3];
say("popped", popped.findIndex((v: any) => { popped.pop(); return v === undefined; }));
const holder = { list: [1, 2, 3] };
function shorten(h: { list: number[] }): void { h.list.length = 1; }
say("alias", holder.list.findIndex((v: any) => { shorten(holder); return v === undefined; }));

// The routes to the same method.
say("call", kinds((cb) => sized.findIndex.call(sized, cb)));
say("apply", kinds((cb) => Reflect.apply(sized.findIndex, sized, [cb])));
say("spread", kinds((cb) => sized.findIndex(...([cb] as [any]))));

// Controls: a dense Array, and the methods that test HasProperty.
const dense = [1, 2];
dense.push(3);
say("dense", kinds((cb) => dense.findIndex(cb)), dense.find((v) => v > 5));
say("some", kinds((cb) => sized.some(cb)));
