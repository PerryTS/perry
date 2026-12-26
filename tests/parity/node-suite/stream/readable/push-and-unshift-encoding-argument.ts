// push(string, encoding) and unshift(string, encoding): the text is in that
// encoding, or UTF-8, whatever the encoding of the stream.
import { Readable } from "node:stream";

const texts: [any, string][] = [
  [undefined, "hé€"], ["utf8", "hé€"], ["hex", "6869"], ["base64", "aGk="], ["latin1", "hé"], ["utf16le", "hé€"],
];
const computed: string = "push";
const show = (chunk: any) => (typeof chunk === "string" ? JSON.stringify(chunk) : chunk.toString("hex"));
for (const objectMode of [false, true]) {
  for (const encoding of [undefined, "utf8", "hex", "base64", "latin1", "utf16le"] as any[]) {
    for (const [argument, text] of texts) {
      for (const method of ["push", "unshift", "computed"]) {
        const stream = new Readable({ encoding, objectMode, read() {} });
        stream.push(text, argument);
        if (method === "push") stream.push(text, argument);
        else if (method === "unshift") stream.unshift(text, argument);
        else (stream as any)[computed](text, argument);
        stream.push(null);
        const length = stream.readableLength;
        const seen: string[] = [];
        await new Promise<void>((done) => {
          stream.on("data", (chunk) => seen.push(show(chunk)));
          stream.on("end", done);
        });
        console.log(objectMode, encoding, argument, method, length, seen.join());
      }
    }
  }
}

class Source extends Readable {
  _read() {
    this.push("6869", "hex");
    this.push(null);
  }
}
for (const encoding of [undefined, "hex", "utf8"] as any[]) {
  for await (const chunk of new Source({ encoding })) console.log("subclass", encoding, show(chunk));
}
console.log(Readable.prototype.push.length, Readable.prototype.unshift.length);
