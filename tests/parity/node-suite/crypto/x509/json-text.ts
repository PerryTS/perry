// JSON.stringify() calls the certificate's toJSON(), which returns its PEM text.
import { X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";

const pem = readFileSync(new URL("../../tls/fixtures/localhost-cert.pem", import.meta.url), "utf8");
const cert = new X509Certificate(pem);
const text = JSON.stringify(pem);
console.log(cert.toJSON() === pem);
console.log(JSON.stringify(cert) === text);
console.log(JSON.stringify({ cert, after: 1 }) === `{"cert":${text},"after":1}`);
console.log(JSON.stringify([cert, 1]) === `[${text},1]`);
console.log(JSON.stringify(cert, null, 2) === text);
console.log(JSON.stringify({ cert }, null, 2) === `{\n  "cert": ${text}\n}`);
console.log(JSON.stringify([cert], null, 2) === `[\n  ${text}\n]`);
console.log(JSON.stringify({ cert, other: 1 }, ["cert"]) === `{"cert":${text}}`);
const seen: string[] = [];
const replaced = JSON.stringify({ cert }, (key, value) => {
  seen.push(`${key}:${typeof value}`);
  return value;
});
console.log(replaced === `{"cert":${text}}`, seen.join());

// A function replacer gets the text, and the certificate itself in its holder.
for (const indent of [undefined, 2]) {
  JSON.stringify(cert, function (this: any, key, value) {
    console.log(key === "", value === pem, this[""] === cert);
    return value;
  }, indent);
}
const wrapped = { toJSON: () => "text" };
JSON.stringify(wrapped, function (this: any, _key, value) {
  console.log(value, this[""] === wrapped);
  return value;
}, 2);
class Named extends X509Certificate {
  extra = 1;
}
console.log(JSON.stringify([new Named(pem)]) === `[${text}]`);
