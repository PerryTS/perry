// `write` in utf16le leaves out half of a code unit.
for (let length = 0; length <= 7; length++) {
  const bytes = Buffer.alloc(7, 0xff);
  console.log(length, bytes.write("a\u20ac\ud83d\ude00", 0, length, "utf16le"), bytes);
}
const rest = Buffer.alloc(5, 0xff);
console.log(rest.write("abc", "ucs2"), rest);
const later = Buffer.alloc(6, 0xff);
console.log(later.write("abc", 1, "utf-16le"), later);
