// A Response, Request or FormData expression is evaluated once when its member
// is one of `Object.prototype` instead of its own class.
let made = 0;
function text(): string { made++; return "b" + made; }
function url(): string { made++; return "http://example.test/" + made; }
function response(): Response { made++; return new Response("x"); }
function form(): FormData { made++; return new FormData(); }
function show(label: string): void { console.log(label, made); made = 0; }

new Response(text()).toString(); show("new Response");
new Response(text()).hasOwnProperty("q"); show("new Response, own");
new Request(url()).toString(); show("new Request");
new Request(url()).hasOwnProperty("q"); show("new Request, own");
response().toString(); show("call");
response().clone().toString(); show("clone");
response().clone().hasOwnProperty("q"); show("clone, own");
form().toString(); show("FormData");
form().hasOwnProperty("q"); show("FormData, own");

// Members with a native form still see their receiver.
console.log(new Response(text(), { status: 201 }).status, new Request(url()).method); show("getters");
const data = form();
data.append("k", "v");
console.log(data.get("k"), data.has("z")); show("form members");
console.log(await response().clone().text()); show("text");
