// A member a host object inherits from its interface prototype is read from
// that prototype: a redefined accessor or method there is what the program sees.
{
  Object.defineProperty(Performance.prototype, "timeOrigin", { get() { return "p"; }, configurable: true }); const v: any = performance.timeOrigin; console.log(typeof v); const n: number = performance.timeOrigin; console.log(n + 1);
}
{
  Object.defineProperty(Performance.prototype, "now", { value: () => "n", configurable: true }); const n: number = performance.now(); console.log(n + 1);
}
{
  Object.defineProperty(Navigator.prototype, "hardwareConcurrency", { get() { return "many"; }, configurable: true }); const n: number = navigator.hardwareConcurrency; console.log(n + 1);
}
