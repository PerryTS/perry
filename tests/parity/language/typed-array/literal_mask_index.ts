// An index made of two literals is their `&`, not the larger literal.
const n = Number("1");
function read() { const t = new Uint8Array(4); t[0] = 7; t[3] = 8; return [t[32 & 3], t[35 & 3], t[3 & 32], t[4 & 4], t[n & 32]]; }
function write() { const t = new Uint8Array(4); t[32 & 3] = 9; t[35 & 3] = 5; t[4 & 4] = 6; return t.join(); }
function wide() { const t = new Int32Array(4); t[64 & 2] = -1; t[66 & 3] += 4; return [t.join(), t[66 & 3]]; }
const three = 3;
function named() { const t = new Uint16Array(4); t[32 & three] = 9; return t[32 & three]; }
console.log(read(), write(), wide(), named());
export {};
