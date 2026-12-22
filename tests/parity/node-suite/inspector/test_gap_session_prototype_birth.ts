import { Session } from "node:inspector";
import { Session as PromiseSession } from "node:inspector/promises";
import { EventEmitter } from "node:events";

const p = Session.prototype;
const q = PromiseSession.prototype;
console.log(Object.getOwnPropertyNames(p).join(","));
console.log(Object.getOwnPropertyNames(q).join(","));
console.log(Object.getPrototypeOf(p) === EventEmitter.prototype, Object.getPrototypeOf(q) === p);
console.log(typeof p.connect, typeof p.post, typeof q.post, q.post !== p.post);
function check(C) {
  const { connect, post, disconnect } = C.prototype;
  const session = new C();
  console.log(Object.getPrototypeOf(session) === C.prototype);
  console.log(session.connect === connect, session.post === post, session.disconnect === disconnect);
  session.connect();
  session.disconnect();
}
check(Session);
check(PromiseSession);
