// `new` of the FinalizationRegistry constructor reached as a VALUE (thread-stream:
// `const FR = global.FinalizationRegistry || Fake; new FR(cb)`) builds a real
// registry, as the direct form does: `register` / `unregister` work and a
// non-callable cleanup throws a TypeError (ECMA-262 26.2.1.1).

const FR: any = (globalThis as any).FinalizationRegistry;
const reg = new FR((held: any) => { console.log("cleanup", held); });
console.log(typeof reg, Object.prototype.toString.call(reg), reg instanceof FinalizationRegistry);
const token = {};
console.log(reg.register({}, "held", token));
console.log(reg.unregister(token));
console.log(reg.unregister({}));

try {
  new FR(5);
  console.log("no throw");
} catch (e) {
  console.log("TypeError:", e instanceof TypeError);
}

// The direct form is unchanged.
const direct = new FinalizationRegistry(() => {});
console.log(Object.prototype.toString.call(direct), direct.unregister({}));
