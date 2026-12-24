var failures = 0;

function check(label, condition) {
  if (!condition) {
    console.log(label);
    failures++;
  }
}

function makeWithReader() {
  var a = { a: 10 };
  with (a) {
    return () => a;
  }
}

check("arrow captures with object environment", makeWithReader()() === 10);

var deleteResult = false;
var deleteScope = { deleteTarget: 1 };
with (deleteScope) {
  deleteResult = delete deleteTarget;
}

check("with delete identifier returns true", deleteResult === true);
check("with delete identifier removes object binding", !("deleteTarget" in deleteScope));

var count = 0;
var scope = { x: 1 };
with (scope) {
  (function() {
    "use strict";
    var caught = false;
    try {
      count++;
      x = (delete scope.x, 2);
      count++;
    } catch (e) {
      caught = e instanceof ReferenceError;
    }
    check("strict with assignment throws ReferenceError after binding deletion", caught);
    count++;
  })();
}

check("strict with assignment evaluates RHS once and resumes", count === 2);
check("strict with assignment leaves deleted property absent", !("x" in scope));

if (failures !== 0) {
  throw new Error("failures: " + failures);
}
console.log("with statement ok");
