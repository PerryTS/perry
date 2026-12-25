"use strict";
// A function whose prototype is relinked no longer inherits call/apply from
// Function.prototype: the call goes to the new prototype (or fails for null).
function probe(k) { return Object.prototype.hasOwnProperty.call(this, k); }
function sloppyThis() { return this === undefined ? "undef" : typeof this; }
const target = {own: 1};
const replacement = {
    call(receiver, k) { return "plain-call:" + k + ":" + (receiver === target); },
    apply(receiver, args) { return "plain-apply:" + args[0] + ":" + (receiver === target); },
};
function check(label, fn) {
    try { console.log(label, fn()); } catch (e) { console.log(label, "throws", e instanceof TypeError); }
}
function run(fn) {
    check("call", () => fn.call(target, "own"));
    check("apply", () => fn.apply(target, ["own"]));
    check("hop", () => (function(f, o) { return f.call(o, "own"); })(fn, target));
    check("hap", () => (function(f, o) { return f.apply(o, ["own"]); })(fn, target));
}
run(probe);
Object.setPrototypeOf(probe, replacement);
run(probe);
Object.setPrototypeOf(probe, null);
run(probe);
Object.setPrototypeOf(probe, Function.prototype);
run(probe);
console.log(sloppyThis.call(7));
