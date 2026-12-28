// A closure in a default parameter value sees the parameters that follow it.
function* one(a: any = () => b, b = 3): any {
  yield a();
}
console.log([...one()].join(), [...one(undefined, 8)].join());

class C {
  *method(a: any = () => b, b = 5): any {
    yield a();
    b = 6;
    yield a();
  }
  static *pattern(a: any = () => b, { b } = { b: 9 }): any {
    yield a();
  }
}
console.log([...new C().method()].join(), [...C.pattern()].join());

function* writes(a: any = (v: any) => { b = v; }, b = 1): any {
  yield b;
  a(5);
  yield b;
}
console.log([...writes()].join());

function* early(a: any = (() => b)(), b = 3): any {
  yield a;
}
try {
  console.log([...early()]);
} catch (e: any) {
  console.log(e.name);
}

function* rest(a: any = () => c, ...c: any[]): any {
  yield a().length;
}
console.log([...rest(undefined, 1, 2)].join());

async function* asyncOne(a: any = () => b, b = 3): any {
  yield a();
}
(async () => {
  for await (const v of asyncOne()) console.log("async", v);
})();
