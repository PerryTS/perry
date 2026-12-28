// The source text of the first, a middle and the last function of a module,
// short ones (stored as they are) and long ones (stored compressed), of a
// function with a loop, of classes, and of a function read twice. No types: Node
// shows the text after it stripped them.
function first(a) { return a + 1; }
function firstLong(a) {
    const words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta"];
    // é 漢字 🙂 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
    // bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
    // cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc
    // dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd
    // eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee
    return words[a % words.length];
}
function middleLoop(values) {
    let sum = 0;
    for (let i = 0; i < values.length; i++) sum += values[i];
    return () => sum;
}
class Middle {
    method(n) { return n * 2; }
    longMethod(n) {
        // 0123456789012345678901234567890123456789012345678901234567890123456789012345
        // 1123456789012345678901234567890123456789012345678901234567890123456789012345
        // 2123456789012345678901234567890123456789012345678901234567890123456789012345
        // 3123456789012345678901234567890123456789012345678901234567890123456789012345
        // 4123456789012345678901234567890123456789012345678901234567890123456789012345
        // 5123456789012345678901234567890123456789012345678901234567890123456789012345
        // 6123456789012345678901234567890123456789012345678901234567890123456789012345
        return n * 3;
    }
}
const arrow = (s) => s + "!";
function lastLong(a) {
    // zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz
    // yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy
    // xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx
    // wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww
    // vvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv
    // uuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuu
    return () => a;
}
function last(a) { return a - 1; }

const m = new Middle();
const all = [
    first, firstLong, middleLoop, middleLoop([1, 2]), Middle, m.method, m.longMethod,
    arrow, lastLong, lastLong(1), last,
];
for (const f of all) {
    const text = f.toString();
    console.log(f.name, text.length, text === f.toString());
    console.log(text);
}
console.log(first(1), firstLong(1), middleLoop([1, 2, 3])(), m.method(2), m.longMethod(2), arrow("a"), lastLong(4)(), last(1));
