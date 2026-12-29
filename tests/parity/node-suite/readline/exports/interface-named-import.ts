// The class by name: with options, or with the streams as arguments.
import * as events from "node:events";
import { createInterface, Interface } from "node:readline";
import { PassThrough } from "node:stream";

const Class = Interface as any;
const input = new PassThrough();
const output = new PassThrough();
const first = new Class({ input, output, prompt: "? " });
const second = new Class(new PassThrough(), output, undefined, false);
console.log(first.getPrompt(), first.input === input, second.output === output, second.terminal);
console.log(second.getPrompt() === "> ", first instanceof Interface, first instanceof events.EventEmitter);
second.close();

const made: any = createInterface({ input: new PassThrough() });
console.log(made instanceof Interface, made.constructor === Interface);
const third = new made.constructor({ input: new PassThrough() });
console.log(third instanceof Interface, typeof third.question);
made.close();
third.close();

const create = createInterface;
const fourth: any = [create].map((make) => make(new PassThrough(), output))[0];
console.log(fourth instanceof Interface, fourth.output === output);
fourth.close();

for (const args of [[{}], [{ input: {} }]]) {
  try {
    new Class(...args);
  } catch (error: any) {
    console.log(error.name, error.message);
  }
}

first.on("line", (line: string) => {
  console.log("line", line);
  first.close();
});
first.on("close", () => console.log("closed"));
input.write("hello\n");
