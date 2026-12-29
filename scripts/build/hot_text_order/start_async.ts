// An async entry: top-level await, file reads through promises, a JSON
// round trip, a class hierarchy and an error that is caught at start.
import { promises as fsp } from "node:fs";
import * as path from "node:path";

class Base { constructor(public readonly name: string) {} describe(): string { return `base ${this.name}`; } }
class Item extends Base { constructor(name: string, public readonly size: number) { super(name); } describe(): string { return `${super.describe()} ${this.size}`; } }

async function readSelf(): Promise<number> {
  try {
    const text = await fsp.readFile(path.join(process.cwd(), "start_async.ts"), "utf8");
    return text.length;
  } catch {
    return -1;
  }
}

async function probe(): Promise<string> {
  try {
    await fsp.stat(path.join(process.cwd(), "no-such-file.json"));
    return "found";
  } catch (e) {
    return (e as NodeJS.ErrnoException).code ?? "error";
  }
}

const items = [new Item("a", 1), new Item("b", 2)];
const size = await readSelf();
const missing = await probe();
const json = JSON.parse(JSON.stringify({ items: items.map((i) => i.describe()), size: size > 0, missing }));
console.log(`async ${json.items.length} ${json.size} ${json.missing}`);
