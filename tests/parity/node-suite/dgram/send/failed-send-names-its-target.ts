// The error of a send names the address the program gave, not the one it was sent to.
import dgram from "node:dgram";

const socket = dgram.createSocket("udp4");
const tooLarge = Buffer.alloc(70000);
const show = (name: string, error: any) =>
  console.log(name, error?.code, error?.syscall, error?.address, error?.port, error?.message);
await new Promise<void>((done) => socket.send(tooLarge, 9, (error) => { show("no address", error); done(); }));
for (const address of ["127.0.0.1", "localhost", null as any]) {
  await new Promise<void>((done) => socket.send(tooLarge, 9, address, (error) => { show(String(address), error); done(); }));
}
socket.close();
