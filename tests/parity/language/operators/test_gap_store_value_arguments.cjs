function sloppy() {
    const value = { tag: "sloppy" };
    const result = (arguments[41] = value);
    if (typeof gc === "function") gc();
    console.log(result === value, result === arguments[41], result.tag, arguments.length);
}
function strict() {
    "use strict";
    const value = { tag: "strict" };
    const result = (arguments[41] = value);
    if (typeof gc === "function") gc();
    console.log(result === value, result === arguments[41], result.tag, arguments.length);
}
sloppy(1);
strict(1);
