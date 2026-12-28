// A refused store is silent in sloppy code and throws in strict code.
const a = Object.freeze([1, 2]);
a[0] = 9;
a[5] = 1;
a["0"] = 3;
a.length = 0;
let i = 1;
a[i] = 7;
a[i]++;
a[i] += 2;
delete a[0];
console.log(JSON.stringify(a), a.length);
(function () {
  "use strict";
  for (const f of [() => { a[0] = 1; }, () => { a[i] = 1; }, () => { a[9] = 1; }]) {
    try {
      f();
      console.log("no");
    } catch (e) {
      console.log(e.name, e.message);
    }
  }
})();
const sealed = Object.seal([1, 2]);
sealed[0] = 5;
sealed[4] = 1;
const closed = Object.preventExtensions([1]);
closed[1] = 2;
closed[0] = 4;
const readOnly = [1];
Object.defineProperty(readOnly, 0, { writable: false });
readOnly[0] = 7;
console.log(JSON.stringify([sealed, closed, readOnly]));
