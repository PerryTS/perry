// Rule ARG-WRITE and the write scans of whole-program facts: inside a `with`
// statement an assignment to a name writes the object's property or, when the
// object has none, the local (the fallback write). Such a write counts as a
// write of the local: for the reads of a loop it sits in, for a definite
// assignment, and in an argument list.
var o = {};
var held = { i: 1 };
var b = new Int32Array(10);
for (var k = 0; k < 10; k++) b[k] = k * 3 + 1;

function chk(x, y) {
  if (x >= 10) throw new Error("big");
}
function rd(i) {
  var v = b[i];
  return v === undefined ? 7 : v + i;
}

// @shape withArg
function withArg(i, q) {
  var r = 0;
  with (o) {
    chk(i, q > 0 ? (i = i + 1000) : 0);
    var v = b[i];
    r = v === undefined ? 7 : v + i;
  }
  return r;
}

// @shape withArgAfter
function withArgAfter(i, q) {
  if (i >= 10) return -1;
  with (o) {
    chk(i, q > 0 ? (i = i + 1000) : 0);
  }
  var v = b[i];
  return v === undefined ? 7 : v + i;
}

// @shape withLoop
function withLoop(i, q) {
  if (i >= 10) return -1;
  var r = 0;
  for (var j = 0; j < 2; j++) {
    var v = b[i];
    r += v === undefined ? 7 : v + i;
    with (o) {
      i = i + 1000 * q;
    }
  }
  return r;
}

// @shape withWhile
function withWhile(i, q) {
  var r = 0;
  var n = 0;
  while (i < 10 && n < 3) {
    var v = b[i];
    r += v === undefined ? 7 : v + i;
    n++;
    with (o) {
      i = i + 4 * q + 1;
    }
  }
  return r + i;
}

// @shape withAssigned
function withAssigned(i, q) {
  var t;
  if (q > 0) {
    with (o) {
      t = i + 1000;
    }
  } else {
    t = i;
  }
  if (t >= 10 && q === 0) return -1;
  var v = b[t];
  return v === undefined ? 7 : v + t;
}

// @shape withProperty
function withProperty(i, q) {
  if (i >= 10) return -1;
  with (held) {
    i = i + 1000;
  }
  var v = b[i];
  return (v === undefined ? 7 : v + i) + held.i;
}

var names = ["withArg", "withArgAfter", "withLoop", "withWhile", "withAssigned", "withProperty"];
var fns = [withArg, withArgAfter, withLoop, withWhile, withAssigned, withProperty];
for (var n = 0; n < fns.length; n++) {
  var s = "";
  for (var k = 0; k < 12; k++) {
    try {
      s += fns[n](k, k & 1) + ",";
    } catch (e) {
      s += "T,";
    }
  }
  console.log(names[n] + ": " + s);
  held.i = 1;
}
