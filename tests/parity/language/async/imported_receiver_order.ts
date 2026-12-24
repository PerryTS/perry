// An imported variable is read before an argument that suspends, as a local is:
// the exporting module can assign it meanwhile.
import { box, change, reset, text } from "./fixtures/live-values.ts";
const later = async () => change();
const show = (name: string, value: any) => { console.log(name, JSON.stringify(value)); reset(); };
async function main() {
  show("charAt", text.charAt(await later()));
  show("charCodeAt", text.charCodeAt(await later()));
  show("optional", text?.charAt(await later()));
  show("slice", text.slice(await later()));
  show("concatenated", text + (await later()));
  show("length", text.length + (await later()));
  show("listed", [text, await later(), text]);
  show("method", box.o.m(await later()));
  show("index", box["o"]["m"](await later()));
}
function* steps(): any { return [text.charAt(yield 1), text?.charAt(yield 2), box.o.m(yield 3)]; }
async function all() {
  await main();
  const it = steps(); it.next(); change(); it.next(1); reset(); it.next(1); change();
  console.log(JSON.stringify(it.next(1)));
}
all();
