import { churn, seen } from "./vars_caller.ts";

var plain: any;
var twice: any;
var twice: any;
var valued: any = "body";
var later: any;
var given: any = undefined;
export var shared: any;
var [left, right]: any = ["body left", "body right"];
let counter = 0;

export function store(tag: string) {
  plain = { tag, deep: [tag] };
  twice = tag + " twice";
  valued = tag + " valued";
  later = tag + " later";
  given = tag + " given";
  shared = { tag: tag + " shared" };
  left = tag + " left";
  inBlock = { tag: tag + " block" };
  inLoop = tag + " loop";
  inTry = tag + " try";
  inCatch = tag + " catch";
  inSwitch = tag + " switch";
  inIf = tag + " if";
  head = tag + " head";
  item = tag + " item";
  key = tag + " key";
  number = tag + " number";
}
export function read() {
  return JSON.stringify([
    plain, twice, valued, later, given, shared, left, right, inBlock, inLoop, inTry, inCatch, inSwitch, inIf,
    head, item, key, number, number === undefined, typeof untouched,
  ]);
}
export function bump() {
  hits = (hits ?? 0) + 1;
  return hits;
}
var hits: any;
var untouched: any;

console.log("start", read(), "hits", hits);
churn();
var later: any = "body later";
{ var inBlock: any; }
console.log("block", JSON.stringify(inBlock));
for (let i = 0; i < 3; i++) {
  var inLoop: any;
  console.log("loop", i, inLoop);
  if (i === 1) inLoop = "round one";
}
try { var inTry: any; throw new Error("x"); } catch { var inCatch: any; }
switch (seen.length) { case 0: var inSwitch: any; break; default: inSwitch = inSwitch + "!"; }
if (seen.length < 0) { var inIf: any = "never"; }
for (var head: any; counter < 2; counter++) head = head + counter;
for (var item of [] as any[]) console.log("never");
for (var key in {}) console.log("never");
for (let i = 0; i < 3; i++) {
  console.log("number", number, number === undefined, typeof number);
  var number: any = i | 0;
}
console.log("end", read(), "hits", bump());
shared = "body shared";
churn();
console.log("last", read());
