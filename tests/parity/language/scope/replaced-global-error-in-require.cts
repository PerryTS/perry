// The CommonJS loader's own errors keep the constructors of program start: a
// replaced `Error` is what the program's `new Error` constructs, and not what
// a failing `require` throws.
const RealError = Error;
const RealTypeError = TypeError;
class Fake {
  text: any;
  constructor(text?: string) { this.text = text; }
}
(globalThis as any).Error = Fake;
(globalThis as any).TypeError = Fake;
function attempt(name: string, id: any) {
  try {
    require(id);
    console.log(name, "loaded");
  } catch (e: any) {
    console.log(name, e instanceof RealError, e instanceof RealTypeError, e instanceof (Fake as any), e.code, e.name);
  }
}
attempt("missing", "./does-not-exist-" + process.argv.length);
attempt("empty", "");
attempt("not a string", process.argv.length);
console.log(new Error("m") instanceof (Fake as any), (new TypeError("t") as any).text);
