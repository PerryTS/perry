// The capture callback takes the error before the listeners. The auxiliary
// callbacks run newest first, and only `true` takes the error.
const p: any = process;
process.on("uncaughtException", (error: any) => console.log("listener", error.message));
p.addUncaughtExceptionCaptureCallback((error: any) => {
  console.log("old", error.message);
  return error.message === "two";
});
p.addUncaughtExceptionCaptureCallback((error: any) => {
  console.log("new", error.message);
  return 1;
});
const later = (message: string, ms: number, before?: () => void) =>
  setTimeout(() => {
    before?.();
    throw new Error(message);
  }, ms);
later("one", 1);
later("two", 10);
later("three", 20, () => {
  p.setUncaughtExceptionCaptureCallback((error: any) => console.log("capture", error.message));
  try {
    p.setUncaughtExceptionCaptureCallback(() => {});
  } catch (error: any) {
    console.log(error.code, error.message);
  }
});
later("four", 30, () => p.setUncaughtExceptionCaptureCallback(null));
