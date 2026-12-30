// What each Buffer method makes of an encoding that is unknown or no string.
function show(label: string, run: () => unknown) {
  try {
    const value = run();
    console.log(label, typeof value === "string" ? JSON.stringify(value) : value);
  } catch (error: any) {
    console.log(label, error.name, error.code, JSON.stringify(error.message));
  }
}

const encodings: any[] = ["nope", "", "UTF8", "buffer", "a\ud800b", 5, 7n, true, {}, [1], new String("nope")];
encodings.push({ toString: () => "zz" }, { toString: () => "hex" });
encodings.forEach((encoding, index) => {
  const at = `#${index}`;
  show(`${at} from`, () => Buffer.from("aGk", encoding));
  show(`${at} toString`, () => Buffer.from("hi").toString(encoding));
  show(`${at} toString of nothing`, () => Buffer.alloc(0).toString(encoding));
  show(`${at} write`, () => Buffer.alloc(4).write("ab", 0, 2, encoding));
  if (typeof encoding !== "string") return;
  show(`${at} byteLength`, () => Buffer.byteLength("aGk", encoding));
  show(`${at} alloc`, () => Buffer.alloc(4, "ab", encoding));
  show(`${at} fill`, () => Buffer.alloc(4).fill("ab", encoding));
  show(`${at} fill a byte`, () => Buffer.alloc(4).fill(5, 1, 3, encoding));
  show(`${at} indexOf`, () => Buffer.from("abab").indexOf("b", 2, encoding));
  show(`${at} lastIndexOf`, () => Buffer.from("abab").lastIndexOf("b", 2, encoding));
  show(`${at} includes`, () => Buffer.from("abab").includes("b", 0, encoding));
  show(`${at} indexOf bytes`, () => Buffer.from("abab").indexOf(Buffer.from("b"), 0, encoding));
});
show("write symbol", () => Buffer.alloc(4).write("ab", 0, 2, Symbol("s") as any));
show("fill null", () => Buffer.alloc(4).fill("ab", null as any));
