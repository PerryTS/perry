const C = 1;
class Writer { write() { C = 2; return C; } }
let constWrite;
try { constWrite = new Writer().write(); } catch (e) { constWrite = e.name; }

let L = 1;
class LetReader { read() { return L; } }
L = 2;
const letValue = new LetReader().read();

class Sym { constructor(n) { this.n = n; } }
const SYM = new Sym(0);
class SymReader { read() { return SYM; } }
const identity = new SymReader().read() === SYM;

module.exports = { constWrite, letValue, identity };
