// `write` is called as a method of the output, whatever kind of object that is.
import http from "node:http";
import type { AddressInfo } from "node:net";
import readline from "node:readline";
import readlinePromises from "node:readline/promises";
import { PassThrough, Writable } from "node:stream";

class Upper extends Writable {
  seen = "";
  override write(chunk: any, ...rest: any[]): boolean {
    this.seen += "<" + String(chunk).toUpperCase() + ">";
    return super.write(chunk, ...rest);
  }
  override _write(chunk: Buffer, _encoding: string, done: () => void): void {
    this.seen += chunk.toString();
    done();
  }
}

class Log {
  seen: string[] = [];
  write(chunk: string): boolean {
    this.seen.push(chunk);
    return true;
  }
}

async function converse(output: any): Promise<void> {
  const input = new PassThrough();
  const rl = readline.createInterface({ input, output, terminal: false, prompt: "p> " });
  rl.prompt();
  rl.setPrompt("q> ");
  rl.prompt();
  const answer = new Promise<string>((resolve) => rl.question("classic? ", resolve));
  input.write("one\n");
  console.log(await answer);
  rl.close();

  const second = new PassThrough();
  const rlp = readlinePromises.createInterface({ input: second, output });
  const promised = rlp.question("promised? ");
  second.write("two\n");
  console.log(await promised);
  rlp.close();
}

function helpers(output: any): void {
  readline.cursorTo(output, 1);
  readline.moveCursor(output, 1, 0);
  readline.clearLine(output, 0);
  readline.clearScreenDown(output);
}

const upper = new Upper();
await converse(upper);
helpers(upper);
console.log(JSON.stringify(upper.seen));

const log = new Log();
await converse(log);
helpers(log);
console.log(JSON.stringify(log.seen));

// The write answers the question that it asks: the callback is there already.
const early = new PassThrough();
const rl = readline.createInterface({
  input: early,
  output: { write: (text: string) => early.write(`to ${text}\n`) } as any,
});
await new Promise<void>((resolve) =>
  rl.question("me", (answer) => {
    console.log("early", answer);
    resolve();
  }),
);
rl.close();

for (const output of [undefined, null]) await converse(output);
await converse(process.stdout);
console.log();

const server = http.createServer(async (_request, response) => {
  await converse(response);
  helpers(response);
  response.end();
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address() as AddressInfo;
const body = await fetch(`http://127.0.0.1:${port}/`).then((response) => response.text());
console.log(JSON.stringify(body));
server.close();
