// Buffer#toString('utf16le') keeps an unpaired surrogate as that code unit
// instead of U+FFFD, so the decoded string is not well formed and round-trips.
const hex = (s: string) => s.split("").map((c) => c.charCodeAt(0).toString(16)).join(" ");

const low = Buffer.from([0x2f, 0xdc]).toString("utf16le");
console.log(low.length, hex(low), low.isWellFormed());

const mid = Buffer.from([0x41, 0x00, 0x00, 0xd8, 0x42, 0x00]).toString("ucs2");
console.log(mid.length, hex(mid), mid.isWellFormed());

const pair = Buffer.from([0x3d, 0xd8, 0x00, 0xde]).toString("utf16le");
console.log(pair.length, hex(pair), pair.isWellFormed(), pair === "\u{1F600}");

const tail = Buffer.from([0x00, 0xd8]).toString("utf16le", 0, 2);
console.log(tail.length, hex(tail), tail.isWellFormed());

const odd = Buffer.from([0x41, 0x00, 0x2f, 0xdc, 0x42]).toString("utf16le");
console.log(odd.length, hex(odd), odd.isWellFormed());
