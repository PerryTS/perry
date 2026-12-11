// A run-time `new Function` body installs the interpreter. With the host's
// `perry.dynamicCode.exclude` (written next to this file by link_absence.py)
// the subsystems that body could name but that this program never uses stay
// out of the link, while the plain JSON/Math/RegExp/Date code still runs.
const parts = [
  "const o = JSON.parse(a);",
  "return JSON.stringify([Math.max(o.x, 2), /b+/.test('abbc'), new Date(0).getTime(), a.length]);",
];
const render = new Function("a", parts.join(" "));
console.log(render('{"x":5}' + process.argv[2].slice(0, 0)));
