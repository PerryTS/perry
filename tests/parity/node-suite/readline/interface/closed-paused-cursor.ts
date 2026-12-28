import readline from "node:readline";
import { PassThrough } from "node:stream";

// The state of an interface, by its type and through an `any`.
for (const terminal of [false, true]) {
  const output = new PassThrough();
  output.resume();
  const typed = readline.createInterface({ input: new PassThrough(), output, terminal });
  const untyped: any = typed;
  const show = (label: string) =>
    console.log(label, untyped.closed, untyped.paused, untyped.cursor, typed.cursor, JSON.stringify(typed.line));
  show("new");
  typed.pause();
  show("paused");
  typed.resume();
  show("resumed");
  typed.write("añ😀");
  show("written");
  typed.write("\n");
  show("entered");
  typed.close();
  show("closed");
}
