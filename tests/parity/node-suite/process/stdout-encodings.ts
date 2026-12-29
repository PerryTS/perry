// process.stdout reads a string in the encoding of the call or its default,
// and refuses an encoding Buffer does not know.
const attempt = (label: string, run: () => unknown) => {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};
const stdout = process.stdout as any;
attempt("unknown:", () => stdout.write("a", "nope"));
attempt("unknown on stderr:", () => (process.stderr as any).write("a", "nope"));
attempt("unknown default:", () => stdout.setDefaultEncoding("nope"));
stdout.write("6f6e650a", "hex");
const returned = stdout.setDefaultEncoding("hex");
stdout.write("74776f0a");
stdout.write("7a65726f0a", "");
stdout.write("three\n", "utf8");
stdout.write(Buffer.from("four\n"));
stdout.setDefaultEncoding("utf8");
stdout.write("five\n");
console.log("returns the stream:", returned === stdout);
