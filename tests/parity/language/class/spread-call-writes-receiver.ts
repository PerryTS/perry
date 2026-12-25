// `o.m(...xs)` runs the member with `this` = `o`, so it may write any field of
// `o`: a number read from the field before says nothing after the call.
const xs: any[] = ["s"];
const top: any = {
  a: 1,
  m(...v: any[]) {
    this.a = v[0];
  },
};
top.m(...xs);
console.log(top.a + 1);

const byKey: any = {
  a: 1,
  m(v: any) {
    this.a = v;
  },
};
const name = "m";
byKey[name](...xs);
console.log(byKey.a + 1);

function inLoop(list: any[]) {
  const o: any = {
    a: 1,
    m(v: any) {
      this.a = v;
    },
  };
  let last: any;
  for (let i = 0; i < 3; i++) {
    o.m(...list);
    last = o.a + 1;
  }
  return last;
}
console.log(inLoop(xs));

// A function held in a declared field is called with the receiver too.
function setA(this: any, v: any) {
  this.a = v;
}
class Held {
  a: number = 1;
  write: any = setA;
  go(v: any[]) {
    this.write(...v);
  }
  hot(v: any[]) {
    let s: any = 0;
    for (let i = 0; i < 3; i++) {
      s = this.a + 1;
      this.write(...v);
    }
    return [s, this.a + 1].join();
  }
}
function held(v: any[]) {
  const h = new Held();
  h.go(v);
  console.log(h.a + 1, new Held().hot(v));
}
held(xs);

export {};
