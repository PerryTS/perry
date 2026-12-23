"use strict";
function put(a: any[], key: string, value: any) {
    try { a[key] = value; console.log("missed"); }
    catch (e: any) { console.log(key, e.name); }
}
const frozen: any = Object.freeze([1, 2]);
put(frozen, "extra", 3);
put(frozen, "length", 1);
put(frozen, "0", 3);
function dynamic(a: any[], key: any, value: any) {
    try { a[key] = value; console.log("missed"); }
    catch (e: any) { console.log(key, e.name); }
}
dynamic(frozen, "extra", 3);
dynamic(frozen, "length", 1);
dynamic(frozen, "0", 3);
