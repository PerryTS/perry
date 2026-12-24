"use strict";
function define(obj, name, value) {
  Object.defineProperty(obj, name, { configurable: true, enumerable: true, writable: true, value });
}
function wrap(target, name, wrapper) {
  const original = target[name];
  define(target, name, wrapper(original, name));
}
module.exports = { wrap, massWrap: (target, names, w) => names.forEach((n) => wrap(target, n, w)) };
