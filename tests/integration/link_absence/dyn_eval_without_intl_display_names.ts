// A run-time `new Function` body links the interpreter, not the display-name tables.
const op = process.argv.length > 0 ? "+" : "-";
console.log(new Function("a", "b", "return a " + op + " b")(2, 3));
