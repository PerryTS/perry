// tls.rootCertificates and module.globalPaths are host arrays of strings
// (realm `elements = string`, held by reference from the namespace):
// their elements are strings, a string method on one runs.
import * as tls from "node:tls";
import * as mod from "node:module";
const roots = tls.rootCertificates;
console.log(roots.length > 0, roots[0].startsWith("-----BEGIN CERTIFICATE-----"));
console.log(roots.every((c) => c.trimEnd().endsWith("-----END CERTIFICATE-----")));
const paths: string[] = (mod as any).globalPaths;
console.log(Array.isArray(paths), paths.every((p) => typeof p.toLowerCase() === "string"));
