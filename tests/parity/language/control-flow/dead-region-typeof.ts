// R-DEAD-REGION: `typeof x` compared with a String is decided by what x holds,
// the rest after an exiting `if` runs only when the other branch would, and
// global names in such regions pass the same gate. The analysis skips code
// that never runs; codegen still emits it, so the output equals Node's,
// including the regions that do run for some values.

// auth-js lib/polyfills.js polyfillGlobalThis
function polyfillGlobalThis(): string {
  if (typeof globalThis === "object") return "native";
  try {
    Object.defineProperty(Object.prototype, "__magic__", {
      get: function () {
        return this;
      },
      configurable: true,
    });
    (globalThis as any).__magic__.globalThis = (globalThis as any).__magic__;
    delete (Object.prototype as any).__magic__;
  } catch (e) {
    if (typeof self !== "undefined") (self as any).globalThis = self;
  }
  return "polyfilled";
}
console.log(polyfillGlobalThis());
console.log("__magic__" in Object.prototype, typeof (globalThis as any).__magic__);

function kind(x: any): string {
  if (typeof x === "function") return "fn:" + x.name;
  if (typeof x !== "object") return "prim:" + typeof x;
  if (x === null) return "null";
  return "obj:" + Object.keys(x).join(",");
}
const values: any[] = [{ a: 1 }, function named() {}, null, 3, "s", [1, 2], class K {}, undefined, true];
for (const v of values) console.log(kind(v));
console.log(kind(new Proxy(function pf() {}, {})), kind(new Proxy({ p: 1 }, {})));

let registry: any = null;
function install(x: any): boolean {
  if (typeof x !== "function") {
    return false;
  }
  registry = x;
  (globalThis as any).installedName = x.name;
  return true;
}
console.log(install({}), registry, (globalThis as any).installedName);
console.log(install(function plugin() {}), typeof registry, (globalThis as any).installedName);

function finallyRuns(x: any): string[] {
  const out: string[] = [];
  try {
    if (typeof x === "object") return out;
    out.push("body");
  } finally {
    out.push("finally");
  }
  return out;
}
console.log(finallyRuns({}).join(","), finallyRuns(1).join(","));

function hoisted(x: any): string {
  if (typeof x === "object") return h();
  function h() {
    return "hoisted";
  }
  var late: string = "rest";
  return late;
}
console.log(hoisted({}), hoisted(1));

function viaVar(x: any): any {
  if (typeof x === "object") {
    w = "assigned-in-then";
    return w;
  }
  var w: any = "rest";
  return w;
}
console.log(viaVar({}), viaVar(2));

outer: for (const a of [[1, {}], [{}, 2]]) {
  for (const b of a) {
    if (typeof b === "object") continue outer;
    console.log("num", b);
  }
}

function sw(x: any, k: number): string {
  let s = "";
  switch (k) {
    case 1:
      if (typeof x === "object") break;
      s += "one;";
    case 2:
      s += "two;";
  }
  return s;
}
console.log(sw({}, 1), sw(1, 1), sw({}, 2));

async function later(x: any): Promise<string> {
  if (typeof x === "function") return "fn";
  await Promise.resolve(0);
  return "after-await";
}
later({}).then((v) => console.log(v));
