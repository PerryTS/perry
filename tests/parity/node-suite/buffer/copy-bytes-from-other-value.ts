// Buffer.copyBytesFrom takes a TypedArray. Any other value is a TypeError.
const parse = (text: string): any => JSON.parse('{"v":' + text + "}").v;
for (const text of ['""', '"abcde"', '"abcdefgh"', "0", "5", "5000000000", "1.1", "-1.1", "2.5e-310", "-2.5e-310", "true", "null", "{}", "[1]"]) {
  try {
    console.log(text, Buffer.copyBytesFrom(parse(text)));
  } catch (e: any) {
    console.log(text, e.name, e.code);
  }
}
console.log(Buffer.copyBytesFrom(new Uint16Array([1, 2, 3]), 1));
