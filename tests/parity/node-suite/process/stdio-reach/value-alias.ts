// K-B1: process.stdout held as a value links the stream.
const o = process.stdout;
o.write("alias write\n");
console.log(typeof o.on, typeof o.write, o === process.stdout);
