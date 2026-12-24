// R-PERF-NOW-UNBORN: `Performance.prototype.now` written before the first
// `performance` read: the first `performance.now()` runs the written one.
const saved = Performance.prototype.now;
Performance.prototype.now = function (this: unknown) {
  return this === performance ? 5 : -5;
};
console.log("patched before the first call:", performance.now());
Performance.prototype.now = saved;
console.log("restored:", typeof performance.now(), performance.now() !== 5);
