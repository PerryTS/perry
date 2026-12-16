function setter(value, tail) { console.log("set", arguments.length, value, tail); }
function getter(tail) { console.log("get", arguments.length, tail); return 1; }
for (const key of ["x", Symbol("y")]) {
    const obj = Object.defineProperty({}, key, {get: getter, set: setter});
    for (const receiver of [obj, Object.create(obj)]) {
        receiver[key] = 2;
        console.log(receiver[key]);
    }
}
function convert(hint, extra) { console.log("hint", arguments.length, hint, extra); return 3; }
console.log(String({[Symbol.toPrimitive]: convert}));
console.log(1 + ({[Symbol.toPrimitive]: convert} as any));
console.log(+{[Symbol.toPrimitive]: convert});
console.log(+{valueOf: getter});
console.log(String({toString: getter}));
const tag = {[Symbol.hasInstance](x, y) { console.log("instance", arguments.length, x, y); return true; }};
console.log(4 instanceof tag);
const date = new Date(0);
date.toISOString = function(x) { console.log("iso", arguments.length, x); return "ok"; };
console.log(date.toJSON());
