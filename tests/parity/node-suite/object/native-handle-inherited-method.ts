// A method that a program adds to the prototype of a native object is called,
// a replaced prototype decides what is inherited, and a call that has run is
// no missing method, whatever it did to the property (#17631).
import http from "node:http"; import https from "node:https"; import crypto from "node:crypto"; import { StringDecoder } from "node:string_decoder";
const id = (x: any): any => x, key = "added" + (process.argv.length ? "Later" : "");
const t = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "threw", e.name); } };
class SubAgent extends http.Agent {} class SubForm extends FormData {}
const kinds: [string, () => any, any][] = [["Agent", () => new http.Agent(), http.Agent], ["https.Agent", () => new https.Agent(), https.Agent], ["Request", () => new Request("http://a/"), Request], ["Response", () => new Response("x"), Response], ["FormData", () => new FormData(), FormData], ["Blob", () => new Blob(["x"]), Blob], ["File", () => new File(["x"], "f"), File], ["StringDecoder", () => new StringDecoder(), StringDecoder], ["SubAgent", () => new SubAgent(), SubAgent], ["SubForm", () => new SubForm(), SubForm]];
for (const [n, make, C] of kinds) {
  const o = id(make());
  C.prototype.addedLater = function () { return undefined; }; t(n + " gives undefined", () => o.addedLater());
  C.prototype.addedLater = function (this: any, a: number, b: number) { return this === o && a + b; }; t(n + " named", () => o.addedLater(1, 2)); t(n + " keyed", () => o[key](3, 4)); t(n + " spread", () => o.addedLater(...[5, 6]));
  Object.defineProperty(C.prototype, "addedLater", { configurable: true, get(this: any) { const self = this; return () => self === o; } }); t(n + " getter", () => o.addedLater());
  C.prototype.notCallable = 1; t(n + " not callable", () => o.notCallable()); delete C.prototype.notCallable;
  delete C.prototype.addedLater; t(n + " deleted", () => o.addedLater());
}
for (const [n, make] of kinds.concat([["ECDH", () => crypto.createECDH("prime256v1"), 0], ["Sign", () => crypto.createSign("sha256"), 0]])) {
  const nothing = id(make()); Object.setPrototypeOf(nothing, null); t(n + " null prototype", () => nothing.toString());
  const other = id(make()); Object.setPrototypeOf(other, { mine() { return undefined; }, valueOf: 1 }); t(n + " own prototype", () => other.mine()); if (!n.startsWith("Sub")) t(n + " own prototype, no function", () => other.valueOf());
}
for (const make of [() => new FormData(), () => new SubForm()]) {
  const form = id(make()); form.append("a", "1");
  t("forEach that hides itself", () => form.forEach(() => { form.forEach = undefined; })); t("then", () => form.forEach(() => {}));
}
for (const n of ["on", "once", "emit", "destroy", "pipe", "listeners"]) { t("StringDecoder." + n, () => id(new StringDecoder())[n]("x", () => {})); t("Response." + n, () => id(new Response("x"))[n]("x", () => {})); t("ECDH." + n, () => id(crypto.createECDH("prime256v1"))[n]("x", () => {})); }
process.exit(0);
