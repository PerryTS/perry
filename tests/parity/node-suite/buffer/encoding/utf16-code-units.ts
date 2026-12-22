// A string becomes bytes by UTF-16 code unit: latin1 and ascii keep the low
// byte of each unit, and a lone surrogate is U+FFFD in utf8.
const texts = ["\u{1F600}", "é€😀\ud83d", "\udc00a", "a\ud800"];
const names: BufferEncoding[] = ["utf8", "latin1", "binary", "ascii", "utf16le", "ucs2"];

for (const text of texts) {
  for (const name of names) {
    const bytes = Buffer.from(text, name);
    console.log(name, bytes.toString("hex"), Buffer.byteLength(text, name) === bytes.length);
    const target = Buffer.alloc(16);
    console.log("write", target.write(text, name), target.toString("hex"));
    console.log("fill", Buffer.alloc(16).fill(text, name).toString("hex"));
    console.log("fill from", Buffer.alloc(16).fill(text, 2, name).toString("hex"));
    console.log("alloc", Buffer.alloc(16, text, name).toString("hex"));
    console.log("search", Buffer.concat([Buffer.alloc(2), bytes]).indexOf(text, 0, name));
  }
}
for (const name of ["hex", "base64", "base64url"] as BufferEncoding[]) {
  console.log(name, Buffer.byteLength(texts[1], name));
}
try {
  Buffer.alloc(4).fill("a", "nope" as any);
} catch (error: any) {
  console.log(error.name, error.code, error.message);
}
// Two halves joined at run time are one character.
const half = (unit: number) => String.fromCharCode(unit);
console.log(Buffer.from(half(0xd83d) + half(0xde00)).toString("hex"));
