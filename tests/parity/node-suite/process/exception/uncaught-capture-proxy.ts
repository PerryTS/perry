// The capture callbacks of an uncaught error can be Proxies of functions.
const p: any = process;
process.on("uncaughtException", (error: any) => console.log("listener", error.message));
const trapped = (name: string, result: any) =>
  new Proxy(() => {}, { apply: (_target, _self, args) => (console.log(name, args.length, args[0].message), result) });
const later = (message: string, ms: number, before?: () => void) =>
  setTimeout(() => {
    before?.();
    throw new Error(message);
  }, ms);

p.addUncaughtExceptionCaptureCallback(trapped("auxiliary", false));
later("one", 1);
later("two", 20, () => p.setUncaughtExceptionCaptureCallback(trapped("capture", undefined)));
try {
  p.setUncaughtExceptionCaptureCallback(new Proxy({}, {}));
} catch (error: any) {
  console.log(error.name, error.code);
}
