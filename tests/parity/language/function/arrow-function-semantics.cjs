let failures = 0;

function check(label, actual, expected) {
  if (actual !== expected) {
    console.log(label + ": expected " + String(expected) + ", got " + String(actual));
    failures = failures + 1;
  }
}

function checkThrowsTypeError(label, fn) {
  try {
    fn();
    console.log(label + ": expected TypeError");
    failures = failures + 1;
  } catch (e) {
    if (!(e instanceof TypeError) && e.name !== "TypeError") {
      console.log(label + ": expected TypeError, got " + String(e && e.name));
      failures = failures + 1;
    }
  }
}

let captured = 1;
const capturedArrow = () => captured;
captured = 10;
check("closure capture observes later write", capturedArrow(), 10);

function makeWithReader() {
  var a = { a: 10 };
  with (a) {
    return () => a;
  }
}
check("arrow captures with object environment", makeWithReader()(), 10);

function makeReader(value) {
  let local = value;
  return () => local;
}
check("returned arrow captures function local", makeReader("local")(), "local");

class Base {
  value() {
    return "base";
  }
}

class Derived extends Base {
  value() {
    const read = () => super.value();
    return read() + "-derived";
  }
}
check("arrow captures lexical super", new Derived().value(), "base-derived");

function Plain() {
  const direct = () => new.target;
  if (direct() === Plain) {
    this.constructed = true;
  }
  this.returnedArrow = () => new.target;
}

const instance = new Plain();
check("arrow sees new.target during constructor", instance.constructed, true);
check("returned arrow keeps lexical new.target", instance.returnedArrow(), Plain);

function NotConstructed() {
  const read = () => new.target;
  return read();
}
check("ordinary call has undefined new.target", NotConstructed(), undefined);

const arrow = () => {};
check("direct anonymous arrow name", (() => {}).name, "");
check("arrow default length 0", ((x = 1) => x).length, 0);
check("arrow length stops before default", ((x, y = 1) => x).length, 1);
check("arrow typeof", typeof arrow, "function");
check("arrow prototype chain", Object.getPrototypeOf(arrow), Function.prototype);
check("arrow has no own prototype", "prototype" in arrow, false);
check("arrow has no own caller", arrow.hasOwnProperty("caller"), false);
check("arrow has no own arguments", arrow.hasOwnProperty("arguments"), false);

checkThrowsTypeError("arrow caller getter", () => {
  arrow.caller;
});
checkThrowsTypeError("arrow caller setter", () => {
  arrow.caller = 1;
});
checkThrowsTypeError("arrow arguments getter", () => {
  arrow.arguments;
});
checkThrowsTypeError("arrow arguments setter", () => {
  arrow.arguments = 1;
});
checkThrowsTypeError("arrow is not constructor", () => {
  new arrow();
});
checkThrowsTypeError("inline arrow is not constructor", () => {
  new (() => {})();
});

let newTargetFunctionCalls = 0;
let newTargetConstructorCalls = 0;
function NewTargetProbe() {
  if (((_) => new.target)(0) !== undefined) {
    newTargetConstructorCalls++;
  }
  newTargetFunctionCalls++;
}
NewTargetProbe();
new NewTargetProbe();
check("arrow lexical new.target function call count", newTargetFunctionCalls, 2);
check("arrow lexical new.target constructor count", newTargetConstructorCalls, 1);

let superCtorCount = 0;
class SuperCallBase {
  constructor() {
    superCtorCount++;
  }
}
class SuperCallDerived extends SuperCallBase {
  constructor() {
    ((_) => super())(0);
  }
}
new SuperCallDerived();
check("arrow lexical super() in constructor", superCtorCount, 1);

if (failures !== 0) {
  throw new Error("arrow function semantics regression failed");
}

console.log("arrow function semantics ok");
