const Session = require("node:inspector").Session;
const PromiseSession = require("inspector/promises").Session;
console.log(Object.getOwnPropertyNames(Session.prototype).join(","));
console.log(Object.getOwnPropertyNames(PromiseSession.prototype).join(","));
console.log(Object.getPrototypeOf(PromiseSession.prototype) === Session.prototype);
const post = PromiseSession.prototype.post;
console.log(typeof post, post === new PromiseSession().post);
