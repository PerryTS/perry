// util.inherits with a module export as the base. A callable export
// (`node:stream`, `node:events`, `node:assert`, `node:module`) is the
// constructor itself: one `prototype`, the same object on every read, which
// the subclass chain reaches. A module namespace object (`node:util`,
// `node:fs`, `node:readline`) has no `prototype`: inherits throws
// ERR_INVALID_ARG_TYPE and the namespace gains no `prototype` property.
const util = require("node:util");
const Stream = require("node:stream");
const EventEmitter = require("node:events");
const assert = require("node:assert");
const Module = require("node:module");
const fs = require("node:fs");
const readline = require("node:readline");
const p1 = Stream.prototype;
const p2 = Stream.prototype;
console.log("stream:", typeof Stream, Stream === Stream.Stream, p1 === p2, p1 === Stream.Stream.prototype);
console.log("stream chain:", Object.getPrototypeOf(Stream.prototype) === EventEmitter.prototype);

function S() {
  Stream.call(this);
}
util.inherits(S, Stream);
const s = new S();
console.log(
  "inherits stream:",
  Object.getPrototypeOf(S.prototype) === Stream.prototype,
  S.super_ === Stream,
  s instanceof Stream,
  s instanceof EventEmitter,
  typeof s.pipe,
);

function E() {
  EventEmitter.call(this);
}
util.inherits(E, EventEmitter);
const e = new E();
let got = 0;
e.on("x", (v) => {
  got = v;
});
e.emit("x", 7);
console.log("inherits emitter:", got, E.super_ === EventEmitter);

const bases = [
  ["assert", assert],
  ["module", Module],
  ["util", util],
  ["fs", fs],
  ["readline", readline],
];
for (const [name, base] of bases) {
  function X() {}
  let r;
  try {
    util.inherits(X, base);
    r = "ok " + (Object.getPrototypeOf(X.prototype) === base.prototype);
  } catch (err) {
    r = "throw " + err.code;
  }
  console.log(name + ":", typeof base, r, typeof base.prototype);
}
