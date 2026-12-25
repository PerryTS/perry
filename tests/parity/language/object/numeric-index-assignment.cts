var failures = [];

function check(label, actual, expected) {
  if (actual !== expected) {
    failures.push(label + ": expected " + String(expected) + ", got " + String(actual));
  }
}

var map = {};
map[1] = "one";
map["two"] = 2;
map["3"] = "tre";

check("numeric write creates property readable by numeric key", map[1], "one");
check("numeric write creates string property", map["1"], "one");
check("string write remains readable", map["two"], 2);
check("numeric string write remains readable", map[3], "tre");

var existing = {1: "one", two: 2};
existing[1] = "uno";
check("numeric write overwrites existing numeric literal key", existing[1], "uno");
check("numeric write overwrites existing string key", existing["1"], "uno");

existing["1"] = 1;
check("string numeric write overwrites same key", existing[1], 1);

existing["two"] = "two";
check("computed string write overwrites existing property", existing.two, "two");

existing.two = "duo";
check("dot write still overwrites existing property", existing["two"], "duo");

if (failures.length !== 0) {
  throw new Error(failures.join("\n"));
}

console.log("numeric index assignment ok");
