// The entry module is itself part of the cycle.
import "./fixtures/import_cycle/vars_entry_caller.ts";

var saved: any;
var valued: any = "body";
export function save(value: string) { saved = { value }; valued = value; nested = value; }
export function load() { return JSON.stringify([saved, valued, nested]); }
console.log("entry", load());
{ var nested: any; }
save("body");
console.log("entry", load());
