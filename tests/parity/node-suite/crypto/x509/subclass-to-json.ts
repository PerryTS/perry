// JSON.stringify() calls the toJSON() of a subclass of X509Certificate, wherever
// it comes from. The certificate is built here.
import { X509Certificate, generateKeyPairSync } from "node:crypto";

const bytes = (tag: number, ...parts: Uint8Array[]) => {
  const content = Buffer.concat(parts);
  const size = content.length;
  const length = size < 128 ? [size] : size < 256 ? [0x81, size] : [0x82, size >> 8, size & 255];
  return Buffer.concat([Buffer.from([tag, ...length]), content]);
};
const sequence = (...parts: Uint8Array[]) => bytes(0x30, ...parts);
const name = sequence(bytes(0x31, sequence(Buffer.from("0603550403", "hex"), bytes(0x0c, Buffer.from("Same")))));
const dates = sequence(
  bytes(0x17, Buffer.from("200101000000Z")),
  bytes(0x17, Buffer.from("400101000000Z")),
);
const algorithm = sequence(Buffer.from("06092a864886f70d01010b", "hex"), bytes(5));
const key = generateKeyPairSync("rsa", { modulusLength: 2048 }).publicKey;
const tbs = sequence(
  bytes(0xa0, bytes(2, Buffer.from([2]))), bytes(2, Buffer.from([1])), algorithm, name, dates, name,
  key.export({ type: "spki", format: "der" }),
);
const der = sequence(tbs, algorithm, bytes(3, Buffer.alloc(257)));


class Own extends X509Certificate { toJSON(): any { return { own: this.subject }; } }
class Heir extends Own {}
class Up extends X509Certificate { toJSON(): any { return super.toJSON().length > 100 ? "up" : "no"; } }
class None extends X509Certificate { extra = 1; }
class Got extends X509Certificate { get toJSON(): any { return () => "got"; } }
class Field extends X509Certificate { toJSON: any = () => "field"; }
class Late extends X509Certificate { }
(Late.prototype as any).toJSON = function () { return "late " + this.subject; };
class Bad extends X509Certificate { toJSON(): any { throw new RangeError("no"); } }
class Args extends X509Certificate { toJSON(key?: any): any { return "key:" + key; } }
for (const C of [Own, Heir, Up, None, Got, Field, Late, Bad, Args] as any[]) {
  try {
    const c = new C(der);
    const cut = (s: string) => String(s).slice(0, 40);
    console.log(C.name, cut(JSON.stringify(c)), cut(JSON.stringify({ c })), cut(JSON.stringify([c, c])), cut(JSON.stringify([c], null, 1)), cut(JSON.stringify({ c }, (k, v) => v)));
  } catch (e: any) { console.log(C.name, e.name, e.message); }
}
