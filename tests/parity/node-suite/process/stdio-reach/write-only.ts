// K-B1 R-STDIO-VALUE-REACH: a program that only writes stdout holds no stream.
process.stdout.write("one\n");
process.stdout.write("two " + 2 + "\n");
function w(s: string) {
  process.stdout.write(s);
}
w("three\n");
const r = process.stdout.write("four\n");
console.log(r);
