import * as timers from "node:timers";
// A callback declared as a function can hold any value at run time: the
// `timers` namespace forms refuse it as the global functions do.
const parse = (text: string): any => JSON.parse('{"v":' + text + "}").v;
const texts = ['""', '"a"', '"abcde"', '"abcdefgh"', "5", "1.1", "-2.5e-310", "true", "null", "{}", "[1]"];
type Callback = (value?: number) => void;
const forms: Record<string, (cb: Callback) => void> = {
  setTimeout: (cb) => { timers.setTimeout(cb, 0); },
  setTimeoutArgs: (cb) => { timers.setTimeout(cb, 0, 1); },
  setInterval: (cb) => { timers.clearInterval(timers.setInterval(cb, 1)); },
  setIntervalArgs: (cb) => { timers.clearInterval(timers.setInterval(cb, 1, 1)); },
  setImmediate: (cb) => { timers.setImmediate(cb); },
  setImmediateArgs: (cb) => { timers.setImmediate(cb, 1); },
};
for (const name of Object.keys(forms)) {
  for (const text of texts) {
    try {
      forms[name](parse(text));
      console.log(name, text, "accepted");
    } catch (e: any) {
      console.log(name, text, e.name, e.code);
    }
  }
}
await new Promise<void>((resolve) => { timers.setTimeout(resolve, 1); });
await new Promise<void>((resolve) => { timers.setImmediate(resolve); });
timers.setTimeout((v?: number) => console.log("fired", v), 0, 7);
