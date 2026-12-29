// The wrappers of `promisify` and `callbackify` pass their arguments on
// unchanged, however often a call of them collects.
import { callbackify, promisify } from "node:util";

const wait = promisify((a: any, b: any, done: any) => done(null, a.a + b.b));
const called = callbackify(async (a: any, b: any) => a.a + b.b);
let wrong = 0;
let kept: any[] = [];
for (let i = 0; i < 60000; i++) {
  if ((await wait({ a: "a" + i }, { b: "b" + i })) !== `a${i}b${i}`) wrong++;
  if (i % 4 === 0) {
    called({ a: "a" + i }, { b: "b" + i }, (_error: any, text: any) => {
      if (text !== `a${i}b${i}`) wrong++;
    });
  }
  kept.push({ i });
  if (kept.length > 5000) kept = [];
}
setImmediate(() => console.log("wrong:", wrong));
