// The message of a wrong socket type does not name the value.
import dgram from "node:dgram";
for (const type of ["x", undefined, 4, { type: "udp5" }] as any[]) {
  try { dgram.createSocket(type); console.log("no error"); } catch (e: any) { console.log(e.name, e.code, e.message); }
}
