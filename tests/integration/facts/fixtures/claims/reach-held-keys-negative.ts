// A method put on the prototype of a constructor a host object holds, read
// by key on an instance. Without the realm table's `held` rows
// (`noreachheldkeys`) the body is still reached: `Temporal.Duration.prototype`
// is the realm's native object, and the store there escapes the function
// (E20), so the knob no longer calls the body inactive (TESTRULE1 B2). The
// suite runs it with the rule on and off; both match Node.
function read(o: any, k: string): any { return o[k]; }
const duration: any = new Temporal.Duration(1, 2, 3, 4);
(Temporal.Duration.prototype as any).describeYears = function (this: any) { return "y=" + this.years; };
console.log(read(duration, "describeYears").call(duration));
