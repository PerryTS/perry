function replace(match, offset, input, end) {
    console.log(arguments.length, match, offset, input, end);
    return "x";
}
console.log("abc".replace("b", replace));
console.log("abc".replace(/(a)(b)(?<c>c)/, function(m, a, b, c, offset, input, groups) {
    console.log(arguments.length, m, a, b, c, offset, input, groups.c);
    return "y";
}));
console.log(JSON.parse("123", function(key, value, ctx) {
    console.log(arguments.length, key, ctx.source);
    return value;
}));
console.log(JSON.stringify({x: {toJSON(key) {
    console.log("json", arguments.length, key); return 42;
}}}, function(key, value) { console.log("replacer", arguments.length, key); return value; }));
