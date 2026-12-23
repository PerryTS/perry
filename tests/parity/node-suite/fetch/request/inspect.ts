// console.log and util.inspect of a Request.
import { inspect } from "node:util";

console.log(new Request("http://example.com/a?b=1"));
const post = new Request("http://example.com/", {
  method: "POST",
  body: "data",
  headers: { "X-Trace": "on" },
  redirect: "manual",
  cache: "no-store",
});
console.log(post);
console.log(await post.text());
console.log({ list: [{ post }] });

const controller = new AbortController();
const aborted = new Request("http://example.com/", { signal: controller.signal });
controller.abort();
console.log(inspect(aborted).includes("signal: AbortSignal { aborted: true }"));
console.log(new Request(post.url, { headers: post.headers }).headers);
