// `var y;` evaluates to nothing (ECMA-262 14.3.2.1): a module body with a
// top-level await keeps the binding's value. `let y;` stores `undefined` each
// time (14.3.1.2).
for (let i = 0; i < 2; i++) { var unrolled: any; console.log("unrolled", unrolled); await 0; unrolled = i; }

const count = Number("3");
for (let i = 0; i < count; i++) { var looped: any; console.log("looped", looped); await 0; looped = i; }

for (let i = 0; i < count; i++) {
  let fresh: any;
  const read = () => fresh;
  console.log("fresh", fresh, read());
  await 0;
  fresh = i;
  console.log("fresh", read());
}

var again: any = 1;
var again: any;
console.log("again", again);

const read = () => late;
late = 5;
var late: any;
console.log("late", late, read());

try {
  inTry = 7;
  await 0;
  var inTry: any;
  console.log("try", inTry);
  throw 1;
} catch {
  var inTry: any;
  console.log("catch", inTry);
  inTry = 8;
} finally {
  var inTry: any;
  console.log("finally", inTry);
}

var never: any;
console.log("never", never);
let lexical: any;
console.log("lexical", lexical);

outer: for (const step of [1, 2]) {
  switch (step) {
    case 1: var inSwitch: any; inSwitch = step; await 0; continue outer;
    default: var inSwitch: any; console.log("switch", inSwitch);
  }
}

export {};
