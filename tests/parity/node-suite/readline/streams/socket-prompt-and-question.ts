// The input and the output are the same socket: a REPL for whoever connects, in
// the clear and over TLS.
import { readFileSync } from "node:fs";
import net from "node:net";
import readline from "node:readline";
import readlinePromises from "node:readline/promises";
import tls from "node:tls";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(fixtures + "localhost-key.pem");
const cert = readFileSync(fixtures + "localhost-cert.pem");

type Session = (socket: net.Socket) => void | Promise<void>;

function converse(secure: boolean, answers: string[], session: Session): Promise<string> {
  return new Promise((resolve) => {
    const accept = (socket: net.Socket) => void session(socket);
    const server = secure ? tls.createServer({ key, cert }, accept) : net.createServer(accept);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address() as net.AddressInfo;
      const client = secure
        ? tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false })
        : net.connect(port, "127.0.0.1");
      let text = "";
      client.setEncoding("utf8");
      client.on("data", (chunk) => {
        text += chunk;
        // One answer for each prompt.
        if (text.endsWith("? ") && answers.length > 0) client.write(answers.shift()!);
      });
      client.on("close", () => server.close(() => resolve(text)));
    });
  });
}

for (const secure of [false, true]) {
  const prompted = await converse(secure, ["bob\n", "\u00f1u\r\n"], (socket) => {
    const rl = readline.createInterface({ input: socket, output: socket, terminal: false });
    rl.setPrompt("name? ");
    rl.on("line", (line) => {
      console.log("line", line);
      if (line !== "bob") return void socket.end("bye\n");
      rl.setPrompt("again? ");
      rl.prompt();
    });
    rl.on("close", () => console.log("closed"));
    rl.prompt();
  });
  console.log(JSON.stringify(prompted));

  const asked = await converse(secure, ["blue\n", "7\n"], (socket) => {
    const rl = readline.createInterface({ input: socket, output: socket });
    rl.question("colour? ", (colour) => {
      rl.question("number? ", (number) => {
        console.log("answers", colour, number);
        readline.cursorTo(socket, 0, 2);
        readline.moveCursor(socket, 1, -1);
        readline.clearLine(socket, 0);
        readline.clearScreenDown(socket, () => socket.end());
      });
    });
  });
  console.log(JSON.stringify(asked));

  const awaited = await converse(secure, ["red\n", "\u20ac 8\n"], async (socket) => {
    const rl = readlinePromises.createInterface({ input: socket, output: socket });
    console.log("first", await rl.question("colour? "));
    console.log("second", await rl.question("number? "));
    await new readlinePromises.Readline(socket).clearLine(0).cursorTo(3).commit();
    rl.close();
    socket.end();
  });
  console.log(JSON.stringify(awaited));
}
