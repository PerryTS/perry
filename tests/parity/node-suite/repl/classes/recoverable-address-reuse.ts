// A `repl.Recoverable` that died leaves nothing behind: a plain SyntaxError
// made later, with an `err` property of its own, is not one.
import repl from "node:repl";

function makeRecoverables(count: number): number {
  let made = 0;
  for (let i = 0; i < count; i++) {
    const error = new repl.Recoverable(new SyntaxError("part " + i));
    if (error instanceof repl.Recoverable) made++;
  }
  return made;
}

function plainOnes(count: number): number {
  let wrong = 0;
  for (let i = 0; i < count; i++) {
    const error: any = new SyntaxError("plain " + i);
    error.err = new Error("inner");
    if (error instanceof repl.Recoverable) wrong++;
  }
  return wrong;
}

let made = 0;
let wrong = 0;
for (let round = 0; round < 20; round++) {
  made += makeRecoverables(200);
  if (typeof globalThis.gc === "function") globalThis.gc();
  wrong += plainOnes(200);
}
console.log("recoverable:", made);
console.log("plain taken for recoverable:", wrong);

const kept = new repl.Recoverable(new SyntaxError("kept"));
plainOnes(200);
console.log("kept:", kept instanceof repl.Recoverable, kept.err.message);
