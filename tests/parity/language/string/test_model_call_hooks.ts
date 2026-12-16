for (const op of ["match", "search", "matchAll", "replace", "split"]) {
    const pattern = {[Symbol[op]](s, extra, tail) {
        console.log(op, arguments.length, s, extra, tail, this === pattern);
        return "ok";
    }};
    "abc"[op](pattern, op === "replace" ? "x" : 2);
}
const re = /a/;
re.exec = function(s, tail) { console.log("exec", arguments.length, s, tail); return null; };
"abc".match(re);
class Pattern extends RegExp {
    static get [Symbol.species]() {
        return function(r, flags, tail) {
            console.log("species", arguments.length, r instanceof RegExp, flags, tail);
            return new RegExp(r, flags);
        };
    }
}
"abc".split(new Pattern("a"));
