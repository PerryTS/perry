function make() { console.log("default"); return 9; }
function f(x: any = make(), ...tail: any[]) {
    console.log(x, arguments.length, 0 in arguments, tail.length, tail[0]);
}
function rest(...xs: any[]) { console.log(xs.length, xs[0]); }
function plain(x: any) { arguments[0] = 8; console.log(x, arguments[0]); }
function relay(x: any) { return x; }
function capture(tag: any) {
    class Local { run(x: any) { console.log(tag, relay(x)); } }
    return new Local();
}
f();
f(undefined);
f(null);
f(1, 2);
plain(1);
rest();
rest(7);
setImmediate(f);
setImmediate(f, undefined);
setImmediate(f, null);
setImmediate(f, 1, 2);
setImmediate(rest);
setImmediate(rest, 3);
setImmediate(capture(6).run);
