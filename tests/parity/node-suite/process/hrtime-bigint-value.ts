// process.hrtime.bigint is a function however a program gets to it.
const kind = (f: () => unknown) => {
  try {
    return typeof f();
  } catch (e: any) {
    return e.message;
  }
};
const hrtime = process.hrtime;
console.log(kind(() => hrtime.bigint()));
const { bigint } = process.hrtime;
console.log(bigint ? kind(() => bigint()) : "none", typeof bigint);
const untyped: any = process.hrtime;
const read = untyped.bigint;
console.log(read ? "present" : "absent", read === bigint);
const now = untyped.bigint ? () => untyped.bigint() : () => "fallback";
console.log(kind(now));
const start = bigint();
console.log(hrtime.bigint() - start >= 0n);
console.log(Object.keys(process.hrtime));
// It is a member of process.hrtime only, not a member of process with a dotted name.
const dotted = "hrtime.bigint";
const untypedProcess: any = process;
console.log(typeof untypedProcess["hrtime.bigint"], typeof untypedProcess[dotted], dotted in process);
console.log(untypedProcess["hrtime.bigint"] ? "present" : "absent", Object.keys(process).includes(dotted));
