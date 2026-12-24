// Regression coverage for Node-compatible TLS server identity matching (#6765).
import tls from "node:tls";

function ok(host: any, cert: any) {
  return tls.checkServerIdentity(host, cert) === undefined;
}
function code(host: any, cert: any) {
  return (tls.checkServerIdentity(host, cert) as any)?.code;
}

console.log("numeric:", code(123, { subject: { CN: "123" } }));
console.log("trailing:", ok("a.example", { subject: { CN: "A.EXAMPLE." } }));
console.log("partial:", ok("a-cb.a.com", { subject: { CN: "*b.a.com" } }));
console.log("top-level:", code("a.com", { subject: { CN: "*.com" } }));
console.log("multiple:", ok("second.example", { subject: { CN: ["first.example", "second.example"] } }));
console.log("unicode separator:", code("foo。bar.example.com", { subject: { CN: "*.example.com" } }));

const ipError: any = tls.checkServerIdentity("127.0.0.1", {
  subject: { CN: "127.0.0.1" },
});
console.log("ip cn:", ipError.code, ipError.reason);

const cert = { subjectaltname: "DNS:good.example" };
const error: any = tls.checkServerIdentity("bad.example", cert);
console.log("error:", error instanceof Error, error.name, Object.keys(error).sort().join(","));
