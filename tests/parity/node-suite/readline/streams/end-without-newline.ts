// What the input leaves after the last newline when it ends: a "\r" ends a
// line, and text that nothing ends is a line but answers no question.
import { createInterface } from "node:readline";
import { PassThrough } from "node:stream";

function run(name: string, parts: string[], question = false) {
  return new Promise<void>((resolve) => {
    const input = new PassThrough();
    const seen: string[] = [];
    const face = createInterface({ input, output: new PassThrough() });
    face.on("line", (line) => seen.push("line " + JSON.stringify(line)));
    face.on("close", () => { console.log(name + ":", seen.join(", ")); resolve(); });
    if (question) face.question("?", (answer) => seen.push("answer " + JSON.stringify(answer)));
    for (const part of parts) input.write(part);
    input.end();
  });
}

await run("text", ["a\nb"]);
await run("carriage return", ["a\r"]);
await run("only a carriage return", ["\r"]);
await run("two carriage returns", ["a\r\r"]);
await run("after a newline", ["a\r\nb\r"]);
await run("text after a carriage return", ["a\rb"]);
await run("question, text", ["a"], true);
await run("question, carriage return", ["a\r"], true);
await run("question, carriage return and text", ["a\rb"], true);
await run("question, newline and text", ["a\nb"], true);

const input = new PassThrough();
input.end("x\ny\r");
for await (const line of createInterface({ input })) console.log("iterator:", JSON.stringify(line));
