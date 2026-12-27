// A nested generator declaration is bound when its function is entered, like
// every other function declaration, wherever its readers stand.
function captures(base: number) {
  return run;
  function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
  function run(n: number) { let s = 0; for (const x of gen(n)) s += x; return s; }
}
console.log("captures", captures(1)(3));

function captureless() {
  return run(3);
  function* gen(n: number) { for (let i = 0; i < n; i++) yield i; }
  function run(n: number) { return [...gen(n)].join(); }
}
console.log("captureless", captureless());

const arrow = (base: number) => {
  const out = run(3);
  function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
  function run(n: number) { return [...gen(n)].join(); }
  return out;
};
console.log("arrow", arrow(1));

class Holder {
  method(base: number) {
    return run(3);
    function* gen(n: number): any { if (n > 0) { yield n + base; yield* gen(n - 1); } }
    function run(n: number) { return [...gen(n)].join(); }
  }
}
console.log("method", new Holder().method(3));

function objectMethod(base: number) {
  return { list() { return [...gen(3)].join(); } };
  function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
}
console.log("object method", objectMethod(1).list());

const inExpression = function (base: number) {
  return { list() { return [...gen(3)].join(); } };
  function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
};
console.log("function expression", inExpression(1).list());

function classMethod(base: number) {
  class A { list() { return [...gen(3)].join(); } }
  const out = new A().list();
  function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
  return out;
}
console.log("class method", classMethod(1));

function parameterDefault(base: number) {
  const f = (it = gen(3)) => [...it].join();
  const out = f();
  function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
  return out;
}
console.log("parameter default", parameterDefault(1));

function twoGenerators(base: number) {
  return run();
  function* outer(): any { yield base; yield* inner(); }
  function* inner() { yield base + 1; }
  function run() { return [...outer()].join(); }
}
console.log("two generators", twoGenerators(1));

function asynchronous(base: number) {
  return run(3);
  async function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
  async function run(n: number) { let s = 0; for await (const x of gen(n)) s += x; return s; }
}
asynchronous(1).then((v) => console.log("async", v));

// The same position for other declarations and in other scopes.
{
  function make(base: number) {
    return run(3);
    async function inner(n: number) { await null; return n + base; }
    function run(n: number) { return inner(n); }
  }
  make(1).then((v) => console.log("async function", v));
}

{
  function make(base: number) {
    return run(3);
    function inner(n: number) { return n + base; }
    function run(n: number) { return inner(n); }
  }
  console.log("plain function", make(1));
}

{
  function make(base: number) {
    {
      return run(3);
      function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
      function run(n: number) { return [...gen(n)].join(); }
    }
  }
  console.log("block", make(1));
}

{
  function make(base: number, k: number) {
    switch (k) {
      case 1:
        return run(3);
      case 2:
        function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
        function run(n: number) { return [...gen(n)].join(); }
    }
  }
  console.log("switch case", make(1, 1));
}

{
  let out = "";
  class A {
    static base = 1;
    static {
      const base = A.base;
      out = run(3);
      function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
      function run(n: number) { return [...gen(n)].join(); }
    }
  }
  console.log("static block", out);
}

{
  class A {
    method(base: number) {
      return run(3);
      function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
      function run(n: number) { return [...gen(n)].join(); }
    }
    get value() {
      const base = 5;
      return run(2);
      function* gen(n: number) { for (let i = 0; i < n; i++) yield i + base; }
      function run(n: number) { return [...gen(n)].join(); }
    }
  }
  console.log("method and getter", new A().method(1), new A().value);
}

{
  function make(base: number) {
    return run() + typeof gen;
    // @ts-ignore
    function* gen() { yield base; }
    function run() { return [...gen()].join(); }
    // @ts-ignore
    function* gen() { yield base + 10; }
  }
  console.log("same name", make(1));
}

{
  function make(base: number): any {
    return run();
    // @ts-ignore
    function* gen(): any { yield base; }
    function run() { return gen(); }
    // @ts-ignore
    function gen(): any { return "plain" + base; }
  }
  console.log("generator then plain", make(1));
}

{
  function make(base: number): any {
    return run();
    // @ts-ignore
    function gen(): any { return ["plain" + base]; }
    function run() { return [...gen()].join(); }
    // @ts-ignore
    function* gen(): any { yield base; }
  }
  console.log("plain then generator", make(1));
}

{
  function make(base: number): any {
    const first = [...gen()].join();
    // @ts-ignore
    function* gen(): any { yield base; }
    const second = [...gen()].join();
    // @ts-ignore
    function* gen(): any { yield base + 10; }
    return first + "|" + second + "|" + [...gen()].join();
  }
  console.log("read between, called early", make(1));
}

{
  function make(): any {
    // @ts-ignore
    function* gen(): any { yield 1; }
    const second = [...gen()].join();
    // @ts-ignore
    function* gen(): any { yield 11; }
    return second + "|" + [...gen()].join();
  }
  console.log("read between", make());
}

{
  function make() {
    let early = "";
    try { early = run(); } catch (e: any) { early = e.name; }
    let held = 7;
    function* gen() { yield held; }
    function run() { return [...gen()].join(); }
    return early + " " + run();
  }
  console.log("dead zone", make());
}

{
  function make() {
    try { return run(); } catch (e: any) { return e.name; }
    const held = 7;
    function* gen() { yield held; }
    function run() { return [...gen()].join(); }
  }
  console.log("dead zone behind return", make());
}

{
  function make() {
    const early = run().catch((e: any) => e.name);
    let held = 7;
    async function* gen() { yield held; }
    async function run() { for await (const x of gen()) return x; }
    return early;
  }
  make().then((v) => console.log("dead zone async", v));
}

{
  function make() {
    {
      let early = "";
      try { early = run(); } catch (e: any) { early = e.name; }
      let held = 7;
      function* gen() { yield held; }
      function run() { return [...gen()].join(); }
      return early + " " + run();
    }
  }
  console.log("dead zone in a block", make());
}

{
  function make() {
    let early = "";
    try { early = [...gen()].join(); } catch (e: any) { early = e.name; }
    let held = 7;
    function* gen() { yield held; }
    return early + " " + [...gen()].join();
  }
  console.log("dead zone, called directly", make());
}
