// net.Socket: setDefaultEncoding(), and "buffer" as the encoding of bytes.
import net from "node:net";

const attempt = (name: string, call: () => unknown) => {
  try {
    console.log(name, call());
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
const server = net.createServer((socket) => {
  const chunks: Buffer[] = [];
  socket.on("data", (chunk) => chunks.push(chunk));
  socket.on("end", () => {
    console.log(Buffer.concat(chunks));
    socket.end();
    server.close();
  });
});
server.listen(0, "127.0.0.1", () => {
  const socket: any = net.connect((server.address() as any).port, "127.0.0.1", () => {
    console.log(socket.setDefaultEncoding("HEX") === socket);
    for (const value of ["nope", undefined, ""]) attempt(`refuses ${value}`, () => socket.setDefaultEncoding(value));
    socket.write("6b65");
    socket.write("text", "utf8");
    socket.write(Buffer.from("bytes"), "buffer");
    attempt("buffer with text", () => socket.write("a", "buffer"));
    socket.write("6b", () => {});
    socket.end("ff");
  });
});
