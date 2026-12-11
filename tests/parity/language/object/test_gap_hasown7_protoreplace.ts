// @ts-nocheck
// Object.prototype cannot be replaced (non-writable): the proven call still runs hasOwnProperty.
const o = { a: 1 };
(function () {
  "use strict";
  try { Object.prototype = { hasOwnProperty() { return "fake"; } }; console.log("assigned"); }
  catch (e) { console.log(e instanceof TypeError); }
})();
let s = 0;
for (let i = 0; i < 3; i++) if (Object.prototype.hasOwnProperty.call(o, "a")) s++;
console.log(s, Object.prototype.hasOwnProperty.call(o, "toString"));
