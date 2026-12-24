// A variable that gets a native handle in one branch and an object of the
// program in the other runs that object's own methods.
import * as http2 from "node:http2";
import { connect, createSecureServer } from "node:http2";
import { createInterface } from "node:readline";
import * as tls from "node:tls";
import { createServer } from "node:tls";

class Own {
  label = "own";
  close() { return `${this.label} close`; }
  on(name: string) { return `${this.label} on ${name}`; }
}
const plain = { close: () => "plain close", on: (name: string) => `plain on ${name}` };
const native = process.argv.length > 50;

function check(name: string, make: (own: any) => any) {
  for (const own of [new Own(), plain]) {
    const c = make(own);
    console.log(name, c);
  }
}

check("tls.createServer", (own) => {
  let c: any;
  if (native) c = tls.createServer({});
  else c = own;
  return `${c.close()}, ${c.on("x")}`;
});
check("createServer", (own) => {
  let c: any;
  if (native) c = createServer({});
  else c = own;
  return `${c.close()}, ${c.on("x")}`;
});
check("http2.createSecureServer", (own) => {
  let c: any;
  if (native) c = http2.createSecureServer({});
  else c = own;
  return `${c.close()}, ${c.on("x")}`;
});
check("createSecureServer", (own) => {
  let c: any;
  if (native) c = createSecureServer({});
  else c = own;
  return `${c.close()}, ${c.on("x")}`;
});
check("http2.connect", (own) => {
  let c: any;
  if (native) c = http2.connect("http://localhost");
  else c = own;
  return `${c.close()}, ${c.on("x")}`;
});
check("connect", (own) => {
  let c: any;
  if (native) c = connect("http://localhost");
  else c = own;
  return `${c.close()}, ${c.on("x")}`;
});
check("createInterface", (own) => {
  let c: any;
  if (native) c = createInterface({ input: process.stdin });
  else c = own;
  return `${c.close()}, ${c.on("x")}`;
});

// The same variable, first the handle and then the program's object.
let later: any;
later = createServer({});
later.close();
later = new Own();
console.log("reassigned", later.close(), later.on("x"));
