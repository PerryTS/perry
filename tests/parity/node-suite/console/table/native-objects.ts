// A Response is a native handle in Perry: its table has a line per own key.
const response: any = new Response("x");
console.table(response);
response.first = 1;
response.second = { a: 2 };
console.table(response);
console.table(response, ["a"]);
console.table([response]);
