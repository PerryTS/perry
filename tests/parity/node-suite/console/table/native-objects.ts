// Response and StringDecoder are native handles in Perry: the table of one has a
// line per own key.
import { StringDecoder } from "node:string_decoder";
const response: any = new Response("x");
console.table(response);
response.first = 1;
response.second = { a: 2 };
console.table(response);
console.table(response, ["a"]);
console.table([response]);
const decoder: any = new StringDecoder("utf8");
console.table(decoder);
decoder.extra = 1;
console.table(decoder);
console.table([decoder], ["encoding", "write"]);
// With properties, a primitive row has no Values column.
console.table([1, { a: 2 }], ["a"]);
console.table([1, 2], []);
