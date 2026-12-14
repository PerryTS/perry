// console.log runs before process.stdout / process.stderr is ever read, then the
// streams are read and write is replaced: the replacement sees later logs only.
console.log("first");
console.error("first-err");
const out = process.stdout as any;
const origOut = out.write.bind(out);
const seen: string[] = [];
out.write = function (this: unknown, chunk: unknown) {
  seen.push(`this===stdout:${this === process.stdout} ${JSON.stringify(String(chunk))}`);
  return true;
};
console.log("second", { x: 1 });
console.log("third");
delete out.write;
origOut(seen.join("\n") + "\n");
console.log("last");
