// Function-style subclasses: Server.call(this) of net and http. Who is returned, who gets the events.
import * as http from "node:http";
import * as net from "node:net";
class State { v: any = 1; }
function run(name: string, Base: any, next: () => void) {
  const st = new State();
  function Sub(this: any) { Base.call(this); }
  Object.setPrototypeOf(Sub.prototype, Base.prototype);
  Object.setPrototypeOf(Sub, Base);
  const o: any = new (Sub as any)();
  const seen: string[] = [];
  o.emit = function (this: any, ev: string, ...rest: any[]) {
    seen.push(ev + ":" + (this === o) + ":" + rest.length);
    st.v = ev;
    return Base.prototype.emit.call(this, ev, ...rest);
  };
  o.on("listening", function (this: any) {
    console.log(name, "listening this", this === o, st.v);
    const r = o.close(function (this: any, e: any) { console.log(name, "callback", this === o, e === undefined); });
    console.log(name, "close returns", r === o, typeof st.v, st.v);
  });
  let closes = 0;
  o.on("close", function (this: any) {
    if (closes++) return; // closing a stopped server emits close again
    console.log(name, "close this", this === o, st.v);
    const again = o.close((e: any) => {
      console.log(name, "again", e.code, seen.join("|"));
      next();
    });
    console.log(name, "again returns", again === o);
  });
  const l = o.listen(0, "127.0.0.1");
  console.log(name, "listen returns", l === o, st.v);
}
run("net", net.Server, () => run("http", http.Server, () => {}));
