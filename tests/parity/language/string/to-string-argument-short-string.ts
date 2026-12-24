// `x.toString("hex")` where `x` is a short string at runtime. A short string holds
// its text in the value's own bits, and those bits are not a buffer's address.
const texts: any[] = ["", "a", "ab", "txt", "abcd", "abcde", "abcdef", "a much longer string", "\u00e9", "\0\0\0"];
const others: any[] = [{ toString: (x: any) => "own " + x }, 255, 255n, true, Buffer.from("hi")];
const hex: string = ["hex"][0];
for (const x of [...others, ...texts]) {
  const call = () => x.toString("hex"), dynamic = () => x.toString(hex), template = () => x.toString(`${"he"}x`);
  for (const f of [call, dynamic, template]) {
    let r: any;
    try { r = JSON.stringify(f()); } catch (e: any) { r = "threw " + e.name; }
    console.log(typeof x, r);
  }
}
for (const x of texts) console.log(JSON.stringify([x.toString("16"), x.toString(16), x.toString(undefined), x.toString()]));
// Text made at run time, and every length around the short-string limit.
for (let n = 0; n < 9; n++) {
  const x: any = "xyzxyzxyz".slice(0, n);
  console.log(n, JSON.stringify(x.toString("utf8")), x.toString("16").length);
}
