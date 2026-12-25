// push and unshift on an array-like object behind an array-typed variable
// return the object they were called on, also when `length` and an index are
// accessors. The log holds the stores and the reads of the index.
const log: string[] = [];

function arrayLike(count: number): any {
  let length = count;
  let first: any = "first";
  const object: any = {
    name: "object" + count,
    get length() {
      return length;
    },
    set length(value: number) {
      log.push("set length " + value);
      length = value;
    },
    get 0() {
      log.push("get 0");
      return first;
    },
    set 0(value: any) {
      log.push("set 0");
      first = value;
    },
    1: "second",
  };
  return Object.setPrototypeOf(object, Array.prototype);
}

function show(label: string, before: any, after: any, result: any): void {
  console.log(label, result, before === after, after.name, log.join(", "));
  log.length = 0;
  console.log(Object.keys(after).join(), after.length, after[0], after[1], after[2]);
  log.length = 0;
}

let shared: number[] = [];
for (let round = 0; round < 3; round++) {
  let local: number[] = arrayLike(2);
  const localBefore = local;
  show("push", localBefore, local, local.push(round));
  show("push two", localBefore, local, local.push(round, 7));
  show("unshift", localBefore, local, local.unshift(round));
  show("unshift two", localBefore, local, local.unshift(round, 7));

  shared = arrayLike(1);
  const sharedBefore = shared;
  show("shared push", sharedBefore, shared, shared.push(round));
  show("shared unshift", sharedBefore, shared, shared.unshift(round));

  let captured: number[] = arrayLike(2);
  const capturedBefore = captured;
  const read = () => captured;
  const pushed = captured.push(round);
  show("captured push", capturedBefore, read(), pushed);
  const unshifted = captured.unshift(round);
  show("captured unshift", capturedBefore, read(), unshifted);
  captured = [];
}
