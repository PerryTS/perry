// A sloppy callback of Map.prototype.forEach and Set.prototype.forEach sees a
// primitive thisArg boxed, and no thisArg as globalThis. A strict one sees the
// value itself.
const seen: string[] = [];
function sloppy(this: any): void {
  seen.push(this === globalThis ? "global" : `${typeof this} ${this}`);
}
function strict(this: any): void {
  "use strict";
  seen.push(`${typeof this} ${this}`);
}
for (const walked of [new Map([[1, 2]]), new Set([1])] as any[]) {
  for (const receiver of [7, "text", true, undefined, null]) {
    walked.forEach(sloppy, receiver);
    walked.forEach(strict, receiver);
  }
}
console.log(seen.join());
