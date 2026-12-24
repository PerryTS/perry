"use strict";
const load = (f) => { try { return f(); } catch (e) { return e.code; } };
module.exports = [
  load(() => require("/nonexistent/perry/missing.mjs")),
  load(() => require("/nonexistent/perry/missing.mts")),
  load(() => require("/nonexistent/perry/missing.cjs")),
  load(() => require("/nonexistent/perry/missing")),
];
try { require("/nonexistent/perry/other.mjs"); } catch (e) { module.exports.push(e.code); }
