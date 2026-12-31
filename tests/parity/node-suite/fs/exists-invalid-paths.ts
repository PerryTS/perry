// fs.existsSync and fs.exists answer false for a path that no other call takes.
import fs from "node:fs";
import { promisify } from "node:util";
const cases: [string, any][] = [["string", "/nowhere/a\0b"], ["existing part", "/\0x"], ["buffer", Buffer.from("/\0x")], ["file URL", new URL("file:///%00x")], ["slash URL", new URL("file:///a%2Fb")], ["http URL", new URL("http://localhost/a")], ["host URL", new URL("file://host/a")], ["empty", ""], ["there", "."]];
for (const [name, p] of cases) {
  let s: any, c: any, q: any;
  try { s = fs.existsSync(p); } catch (e: any) { s = "throws " + e.code; }
  try { c = await new Promise((r) => fs.exists(p, r)); } catch (e: any) { c = "throws " + e.code; }
  try { q = await promisify(fs.exists)(p); } catch (e: any) { q = "throws " + e.code; }
  console.log(name, s, c, q);
}
