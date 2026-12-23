// options.encoding decodes a string key on every path that makes an Hmac.
import * as crypto from "node:crypto";
import { createHmac, Hmac } from "node:crypto";

(process as any).noDeprecation = true;

const byValue: any = crypto.createHmac;
const hex: any = { encoding: "hex" };

function show(label: string, run: () => any) {
  try {
    console.log(label, run());
  } catch (err: any) {
    console.log(label, "throws", err.name, err.code, err.message);
  }
}

const finish = (h: any) => h.update("x").digest("hex");
show("chain", () => crypto.createHmac("sha256", "6162", { encoding: "hex" }).update("x").digest("hex"));
show("chain var", () => crypto.createHmac("sha512", "6162", hex).update("x").digest("hex"));
show("local", () => {
  const h = createHmac("sha256", "6162", hex);
  h.update("x");
  return h.digest("hex");
});
show("new named", () => finish(new Hmac("sha256", "6162", hex)));
show("new member", () => finish(new crypto.Hmac("sha256", "6162", hex)));
show("value", () => finish(byValue("sha256", "6162", hex)));

const options: any[] = [
  undefined, null, 1, "hex", {}, { encoding: undefined }, { encoding: null }, { encoding: "" },
  { encoding: "utf8" }, { encoding: "buffer" }, { encoding: "base64" }, { encoding: "latin1" },
  { encoding: "bogus" }, { encoding: 5 },
  { encoding: true }, { encoding: false },
];
for (const o of options) {
  show(`value ${JSON.stringify(o)}`, () => finish(byValue("sha256", "6162", o)));
  show(`direct ${JSON.stringify(o)}`, () => finish(crypto.createHmac("sha256", "6162", o)));
}
show("odd hex", () => finish(byValue("sha256", "616", hex)));
show("buffer key", () => finish(byValue("sha256", Buffer.from("6162"), { encoding: "bogus" })));

const read = { get encoding() { console.log("read"); return "hex"; } } as any;
show("bad key", () => crypto.createHmac("nope", 5 as any, read));
show("bad digest", () => crypto.createHmac("nope", "6162", read));
show("bad name", () => crypto.createHmac(5 as any, "6162", read));
