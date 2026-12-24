// The inline store of a late key: no operation in this module takes the
// local's proof away (no delete, no integrity call, no accessor), so each add
// below is a store into the slot the literal's one layout reserves.
function show(tag: string, o: any): void {
    const seen: string[] = [];
    for (const k in o) seen.push(k);
    console.log(tag, "mouse" in o, o.hasOwnProperty("mouse"), Object.keys(o).join(), seen.join(), JSON.stringify(o), JSON.stringify({ ...o }), JSON.stringify(Object.entries(o)));
}
let hits = 0;
function plain(i: number, v: any): any {
    const item: any = { name: "a", event: "press" };
    if (i === -1) hits++;
    item.mouse = v;
    return item;
}
function conditional(c: boolean, v: any): any {
    const item: any = { name: "c", event: "press" };
    if (c) item.mouse = v;
    if (item.mouse === undefined) hits++;
    return item;
}
function inLoop(n: number): any {
    const item: any = { name: "l", event: "press" };
    for (let i = 0; i < n; i++) {
        if (item.mouse === undefined) hits += 100;
        item.mouse = i * 2;
        hits += item.mouse;
    }
    return item;
}
function fresh(i: number): any {
    const item: any = { name: "f", event: "press" };
    if (i === -1) hits++;
    item.mouse = { at: i, tail: [i] };
    return item;
}
function overwrite(i: number): any {
    const item: any = { name: "o", event: "press" };
    if (i === -1) hits++;
    item.mouse = { at: i };
    if (i > 2) item.mouse = 7;
    if (i > 4) item.mouse = "s" + i;
    return item;
}
function declaredToo(i: number, v: any): any {
    const item: any = { name: "d", event: "press" };
    if (i === -1) hits++;
    item.event = "drag" + i;
    item.mouse = v;
    item.event = item.event + "!";
    return item;
}
function withFunction(i: number): any {
    const item: any = { name: "m", event: () => i + 41 };
    if (i === -1) hits++;
    item.mouse = i;
    return item;
}
function undef(i: number): any {
    const item: any = { name: "u", event: "press" };
    if (i === -1) hits++;
    item.mouse = undefined;
    return item;
}
function creator(i: number): any {
    let s = 0;
    for (let k = 0; k < i; k++) {
        if (k % 3 === 0) s += k;
        else if (k % 5 === 0) s -= 1;
        else s ^= k;
    }
    const item: any = { name: "n" + s, event: "press" };
    if (s < -5) hits++;
    return item;
}
function outlined(i: number, v: any): any {
    const item: any = creator(i);
    if (i === -1) hits++;
    item.mouse = v;
    return item;
}
show("plain", plain(1, { x: 1 }));
show("plain num", plain(2, 2.5));
show("cond yes", conditional(true, [1]));
show("cond no", conditional(false, [1]));
show("loop 0", inLoop(0));
show("loop 4", inLoop(4));
show("fresh", fresh(3));
for (let i = 1; i < 7; i += 2) show("overwrite " + i, overwrite(i));
show("declared", declaredToo(1, "v"));
const f = withFunction(1);
show("function", f);
console.log(f.event());
show("undefined", undef(1));
show("outlined", outlined(30, { y: 2 }));
// Added by a function that does not know the object, after and instead.
function addLater(o: any, v: any): void { o.mouse = v; }
const c = conditional(false, 0);
addLater(c, 5);
show("added later", c);
addLater(c, 6);
show("stored later", c);
const copy: any = { ...conditional(false, 0) };
copy.other = 1;
addLater(copy, 7);
show("copy", copy);
// Fresh objects in the late slot survive collections.
const kept: any[] = [];
for (let i = 0; i < 300000; i++) {
    const o = fresh(i);
    if (i % 1000 === 0) kept.push(o);
}
let total = 0;
for (const k of kept) total += k.mouse.at + k.mouse.tail[0] + k.event.length;
console.log(kept.length, total, hits);
