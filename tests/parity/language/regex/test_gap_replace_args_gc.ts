// MEM2 R1 GC pressure: replace's per-result argument cells must stay rooted
// while later captures run user code that allocates. Each capture of the
// fake exec result is a number or an object, so its ToString makes a fresh
// string that only the argument cell holds; the next capture's toString
// allocates enough to collect (and, under PERRY_GC_FORCE_EVACUATE, move).
let sink: unknown[] = [];
function churn(n: number): number {
  let total = 0;
  for (let i = 0; i < n; i++) {
    const o = { a: i, b: "s" + i, c: [i, i + 1, i + 2] };
    sink.push(o);
    if (sink.length > 512) sink = [];
    total += o.c.length;
  }
  return total;
}
function heavy(tag: string) {
  return {
    toString() {
      churn(4000);
      return tag;
    },
  };
}
function fakeRegExp(rounds: number) {
  let calls = 0;
  return {
    lastIndex: 0,
    flags: "g",
    exec(s: string) {
      if (calls >= rounds) return null;
      calls++;
      const base = calls * 1000;
      return {
        length: 6,
        0: "x",
        1: base + 1,
        2: base + 2.5,
        3: heavy("H" + calls),
        4: base + 4,
        5: heavy("K" + calls),
        index: calls - 1,
        groups: undefined,
      };
    },
  };
}
const replace = RegExp.prototype[Symbol.replace] as any;
let check = 0;
for (let round = 0; round < 30; round++) {
  const out = replace.call(fakeRegExp(3), "xxxx", "[$1,$2,$3,$4,$5]");
  const fn = replace.call(fakeRegExp(3), "xxxx", (...a: unknown[]) => {
    churn(2000);
    return a.slice(0, 6).join("|") + "@" + a[6];
  });
  if (round === 0 || round === 29) {
    console.log(out);
    console.log(fn);
  }
  check += out.length + fn.length;
}
console.log("check " + check);

// Named groups (general path): a replacer that allocates heavily between
// matches, and captures that must survive it.
const re = /(?<word>[a-z]+)(?<num>\d+)?/g;
let text = "";
for (let i = 0; i < 200; i++) text += "w" + i + (i % 3 ? "q" : "") + " ";
let seen = 0;
const r1 = text.replace(re, (m: string, w: string, n: string | undefined, pos: number, s: string, g: any) => {
  churn(300);
  seen++;
  return "<" + g.word + ":" + (n === undefined ? "-" : n) + ":" + (w === g.word) + ">";
});
console.log(r1.length + " " + seen + " " + r1.slice(0, 60));
const r2 = text.replace(re, "[$<num>/$1/$&]");
console.log(r2.length + " " + r2.slice(0, 60));
console.log("done");
