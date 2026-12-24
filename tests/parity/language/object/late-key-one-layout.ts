// A literal born in key(), inlined into mouseKey, gains a key after birth.
// The class has one layout, which every checked read admits: the object must
// stay on it when the key is added (a facts-verifying build stopped at the
// read of `event` while the add moved the object to a second descriptor).
function key(name) {
    return { name, event: "press" };
}
function mouseKey(params, final) {
    const parts = params.slice(1).split(";");
    const code = 0;
    const x = 5;
    const y = 5;
    if (!(code >= 0)) {
        return null;
    }
    const item = key("mouse");
    const button = "left";
    let action = "press";
    if (code) {
        action = "s";
    }
    item.mouse = 1;
    return item;
}
function isTyped(item) {
    return item.event !== "release";
}
function read(input) {
    const keys = [];
    const end = input.length - 1;
    keys.push(mouseKey(input.slice(2, end), input[end] ?? ""));
    isTyped(keys[0]);
    return keys;
}
const b = read("\x1b[<0;5;5M");
console.log(b.length, b[0].name, b[0].event, JSON.stringify(b[0].mouse));
