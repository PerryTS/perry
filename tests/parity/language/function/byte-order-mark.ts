// This file starts with a byte order mark, which is no part of the program.
function add(a, b) { return a + b; }
console.log(add.toString());
class K { m() { return 1; } }
console.log(K.toString());
console.log(add(1, 2), new K().m());
