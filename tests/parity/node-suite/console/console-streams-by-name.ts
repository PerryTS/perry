import { Console } from "node:console";

const streams = console as any;
console.log(streams._stdout === process.stdout, streams._stderr === process.stderr);
console.log(typeof streams._stdout.write);
streams._stdout.write("written\n");

const own = new Console(process.stderr) as any;
console.log(own._stdout === process.stderr, own._stderr === process.stderr);
console.log(Object.keys(own).includes("_stdout"));
