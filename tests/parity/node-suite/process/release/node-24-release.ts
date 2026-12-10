// Perry presents one Node 24 release everywhere the version is observable:
// process.version, process.versions, the node:process exports, process.release
// and navigator.userAgent agree. The parity oracle is a newer Node, so this
// case carries Perry's expected output (no patch number in it).
import { version as importedVersion, versions as importedVersions } from "node:process";

const major = Number(process.versions.node.split(".")[0]);
console.log("version is v24:", process.version.startsWith("v24."));
console.log("versions.node matches version:", process.versions.node === process.version.slice(1));
console.log("major:", major);
console.log("modules:", process.versions.modules);
console.log("napi:", process.versions.napi);
console.log("v8 is a string:", typeof process.versions.v8 === "string");
console.log("node:process version:", importedVersion === process.version);
console.log("node:process versions.node:", importedVersions.node === process.versions.node);
console.log("release.name:", process.release.name);
console.log("userAgent:", navigator.userAgent === `Node.js/${major}`);
