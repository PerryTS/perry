// A declared view read back through .buffer holds the view's own bytes.
import { execFileSync } from "node:child_process";

const text = "a text of thirty-two characters.";
const bytes = async (): Promise<any> => (new Blob([text]) as any).bytes();
{
  const value = await bytes();
  const all = new Uint8Array(value.buffer);
  let out = "";
  for (let i = 0; i < all.length; i++) out += all[i].toString(16).padStart(2, "0");
  console.log("indexed loop", out === Buffer.from(text).toString("hex"));
}
{
  const value = execFileSync("node", ["-e", `process.stdout.write("${text}")`]);
  const all = new Uint8Array(value.buffer);
  let out = "";
  for (let i = 0; i < value.length; i++) out += all[value.byteOffset + i].toString(16).padStart(2, "0");
  console.log("indexed loop, child output", out === Buffer.from(text).toString("hex"));
}
{
  const value = await bytes();
  let i = 0;
  let same = true;
  for (const b of new Uint8Array(value.buffer)) same = same && b === value[i++];
  console.log("for-of", same, i);
}
{
  const value = await bytes();
  const word = new Uint32Array(value.buffer)[0];
  console.log("one word", word === Buffer.from(text).readUInt32LE(0));
}
{
  const value = await bytes();
  const read = (view: any, at: number) => view[at];
  console.log("passed on", read(new Uint8Array(value.buffer), 3) === text.charCodeAt(3));
}
{
  const value = await bytes();
  const all = new Uint8Array(value.buffer);
  console.log("spread", [...all].join() === [...value].join(), Buffer.from(value.buffer).toString() === text);
}
