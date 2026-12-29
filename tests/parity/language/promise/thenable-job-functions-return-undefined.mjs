// What the functions a built-in hands to a program's own `then` return
// (ECMA-262 27.2.1.3.1 step 7 and 27.2.1.3.2 step 16, 27.2.4.1.3 and kin:
// undefined).
const lines = [];
function show(label, which, r) {
  lines.push([label, which, r === undefined, typeof r, r ?? "nullish"].join(" "));
}
// A promise whose own `then` calls one of the two functions it is given.
function own(label, which) {
  const p = Promise.resolve(1);
  p.then = function (ok, bad) {
    const f = which === "ok" ? ok : bad;
    show(label, which, f(which === "ok" ? "v" : new Error("e")));
  };
  return p;
}
// An object with a `then`.
function thenable(label, which) {
  return {
    then(ok, bad) {
      const f = which === "ok" ? ok : bad;
      show(label, which, f(which === "ok" ? "v" : new Error("e")));
    },
  };
}
const quiet = (p) => p.then(() => {}, () => {});
for (const which of ["ok", "bad"]) {
  for (const [kind, make] of [["own", own], ["thenable", thenable]]) {
    const t = kind === "thenable";
    quiet(Promise.all([make(`all ${kind}`, which)]));
    quiet(Promise.race([make(`race ${kind}`, which)]));
    quiet(Promise.allSettled([make(`allSettled ${kind}`, which)]));
    quiet(Promise.any([make(`any ${kind}`, which)]));
    if (t) quiet(Promise.resolve(make(`resolve ${kind}`, which)));
    quiet(new Promise((r) => r(make(`executor ${kind}`, which))));
    quiet(Promise.resolve().then(() => make(`then-return ${kind}`, which)));
    if (t) quiet((async () => make(`async-return ${kind}`, which))());
    if (t) quiet((async () => { await make(`await ${kind}`, which); })());
    quiet(Promise.reject(0).catch(() => make(`catch-return ${kind}`, which)));
    if (t) quiet(Promise.resolve().finally(() => make(`finally-return ${kind}`, which)));
  }
}
// The two functions of an executor and of withResolvers.
new Promise((ok, bad) => { show("executor fn", "ok", ok(1)); show("executor fn", "bad", bad(2)); });
{
  const w = Promise.withResolvers();
  show("withResolvers", "ok", w.resolve(1));
  show("withResolvers", "bad", w.reject(2));
}
setTimeout(() => { lines.sort(); console.log(lines.join("\n")); }, 50);
