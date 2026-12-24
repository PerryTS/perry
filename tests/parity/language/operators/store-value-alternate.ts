let seen: any;
const other: any = { set 0(value: any) {
    if (typeof gc === "function") gc();
    seen = value;
} };
function put(a: number[], value: any) { return (a[0] = value); }
const fast = [1, 2];
let hits = 0;
for (let i = 0; i < 1000; i++) {
    if (i % 2 === 0) {
        const result = put(fast, i);
        if (result === i && fast[0] === i) hits++;
    } else {
        const result = put(other, { id: i });
        if (result === seen && result.id === i) hits++;
    }
}
console.log(hits, fast[0], seen.id);
