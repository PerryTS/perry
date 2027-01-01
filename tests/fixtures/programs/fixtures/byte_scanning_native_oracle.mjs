// Node oracle for Perry's explicit NativeArena disposal contract. Perry uses
// its real arena implementation; Node checks the same contract for indexed reads and stores,
// and for the methods of a view, whose buffer is then detached.
import { registerHooks } from "node:module";
registerHooks({ resolve(specifier, context, next) {
  return specifier === "perry/native" ? { url: import.meta.url, shortCircuit: true } : next(specifier, context);
} });
export const NativeArena = { alloc(size) {
  const backing = new ArrayBuffer(size);
  let disposed = false;
  const check = (key) => {
    if (disposed && typeof key === "string" && /^\d+$/.test(key)) throw new TypeError("NativeArena has been disposed");
  };
  const wrap = (bytes) => new Proxy(bytes, {
    get(target, key) {
      check(key);
      const value = Reflect.get(target, key, target);
      if (key === "subarray") return (...args) => wrap(target.subarray(...args));
      return typeof value === "function" ? value.bind(target) : value;
    },
    set(target, key, value) {
      // The arena is tested after the value is converted.
      if (typeof value === "object") value = Number(value);
      check(key);
      return Reflect.set(target, key, value, target);
    },
  });
  return {
    view: (kind, offset, length) => wrap(new kind(backing, offset, length)),
    dispose() { disposed = true; if (!backing.detached) backing.transfer(); },
  };
} };
globalThis.NativeMemory = {
  fillU32(view, value) { view[0]; for (let i = 0; i < view.length; i++) view[i] = value; },
  copy(to, from) { to[0]; from[0]; for (let i = 0; i < Math.min(to.length, from.length); i++) to[i] = from[i]; },
};
