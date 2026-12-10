// A method call performs its Get and Call at any recursion depth (ECMA-262 13.3.6). The generic
// dispatcher once stopped at 512 nested calls and returned one shared empty object without reading
// or calling the method, so a deep fused call through a Proxy (or any receiver that reaches ...
class Box { v: any = 17; }
const seen = new Box();
const ended = { numberOrMarker: 17 };
const obj = new Proxy({ step(n: number, x: any): any {
    if (n === 0) return ended;
    return walk(n - 1);
} }, {});
function walk(n: number): any {
    let x = seen.v;
    if (x === -1) return ended;
    return obj.step(n, x - 0);
}
const first = walk(550);
seen.v = first.numberOrMarker;
const again = walk(550);
console.log("first", first === ended, seen.v);
console.log("again", again === ended, again.numberOrMarker);
