// A Set the runtime hands back to a program that never names Set or Map.
const host: any = process;
const flags = host.allowedNodeEnvironmentFlags;
let seen = 0;
for (const flag of flags) seen++;
console.log(seen > 0, flags.has("--no-warnings"), flags.values().next().done);
console.log(host["allowed" + "NodeEnvironmentFlags"].keys().next().done);
