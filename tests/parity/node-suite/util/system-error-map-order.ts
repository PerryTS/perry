// getSystemErrorMap() iterates in libuv's UV_ERRNO_MAP order, not by code.
import { getSystemErrorMap, getSystemErrorName } from "node:util";

const map = getSystemErrorMap();
const names = [...map.values()].map(([name]) => name);
console.log("size:", map.size);
console.log("names:", names.join(" "));
console.log("first:", names.slice(0, 3).join(","), "last:", names.at(-1));
console.log("keys agree:", [...map].every(([code, [name]]) => getSystemErrorName(code) === name));
