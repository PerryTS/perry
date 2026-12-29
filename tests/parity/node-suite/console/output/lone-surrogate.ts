// A string holding a lone surrogate: printed text carries U+FFFD in its place,
// as node's UTF-8 stream writes it, and an inspected (quoted) string escapes
// it as `\udXXX` (#17149).
const lead = String.fromCharCode(0xd800) + "a";
const trail = "x" + String.fromCharCode(0xdc00);
console.log("\uD800a");
console.log(lead);
console.log(trail, 1);
console.log("p", lead, `${trail}!`);
console.log("%s|%s", lead, trail);
console.log([lead], { k: trail });
console.log([lead + "'"], new String(trail));
console.error(lead);
console.log(lead.length, trail.length, JSON.stringify(lead));
console.log(new Set([lead]), new Map([[trail, lead]]));
