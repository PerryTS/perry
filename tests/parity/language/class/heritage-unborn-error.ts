// R-HERITAGE-UNBORN: builtin Error-family heritage defined before the program
// touches the realm's global; everything below resolves %Error% on first use.
class AppError extends Error {}
class BadInput extends TypeError {
  code: number;
  constructor(message: string, code: number) {
    super(message);
    this.name = "BadInput";
    this.code = code;
  }
}
class OutOfRange extends RangeError {
  get kind() {
    return "range";
  }
}
class Deeper extends AppError {}

const a = new AppError("boom");
console.log(a instanceof AppError, a instanceof Error, a.message, a.name);
console.log(String(a), Object.prototype.toString.call(a));
console.log(typeof a.stack, String(a.stack).split("\n")[0]);
const b = new BadInput("nope", 7);
console.log(b instanceof BadInput, b instanceof TypeError, b instanceof Error, b.name, b.code);
console.log(String(b.stack).split("\n")[0]);
const r = new OutOfRange("far");
console.log(r instanceof RangeError, r.kind, r.name, r.message);
const d = new Deeper("deep");
console.log(d instanceof Deeper, d instanceof AppError, d instanceof Error, d.name);
console.log(Object.getPrototypeOf(AppError) === Error, Object.getPrototypeOf(BadInput) === TypeError);
console.log(Object.getPrototypeOf(AppError.prototype) === Error.prototype);
console.log(Object.getPrototypeOf(OutOfRange.prototype) === RangeError.prototype);
console.log(Object.getPrototypeOf(Deeper) === AppError);
console.log(AppError.captureStackTrace === Error.captureStackTrace, AppError.name, Deeper.name);
// A later write to the global binding does not change a defined heritage.
const original = Object.getPrototypeOf(TypeError);
(globalThis as any).Error = class Replaced {};
console.log(Object.getPrototypeOf(AppError) === original, new AppError("x") instanceof original);
