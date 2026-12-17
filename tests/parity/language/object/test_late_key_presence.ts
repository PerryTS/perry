// A key added to an object literal after birth takes the slot its class's one
// layout reserves for it. The key must be absent everywhere until the store
// runs, and present everywhere, in order, afterwards.
function show(tag: string, o: any): void {
    const seen: string[] = [];
    for (const k in o) seen.push(k);
    const copy = { ...o };
    console.log(
        tag,
        "mouse" in o,
        Object.prototype.hasOwnProperty.call(o, "mouse"),
        Object.keys(o).join(),
        seen.join(),
        JSON.stringify(o),
        JSON.stringify(Object.entries(copy)),
        JSON.stringify(Object.getOwnPropertyDescriptor(o, "mouse")),
    );
}

// Inlined creator.
function key(name: string): any {
    return { name, event: "press" };
}
// Non-inlined creator.
function bigKey(name: string, n: number): any {
    let sum = 0;
    for (let i = 0; i < n; i++) {
        if (i % 3 === 0) sum += i;
        else if (i % 5 === 0) sum -= 1;
        else sum ^= i;
    }
    const o: any = { name, event: sum > 0 ? "press" : "release" };
    if (sum > 1e9) return null;
    return o;
}

function straight(v: any): any {
    const item: any = { name: "a", event: "press" };
    const before = item.mouse;
    item.mouse = v;
    const after = item.mouse;
    console.log("straight", before, JSON.stringify(after));
    return item;
}
function late(): any {
    const item: any = { name: "a", event: "press" };
    return item;
}
function conditional(c: boolean): any {
    const item: any = { name: "c", event: "press" };
    if (c) {
        item.mouse = { x: 1 };
    }
    const m = item.mouse;
    console.log("conditional", c, m === undefined, JSON.stringify(m));
    return item;
}
function inLoop(n: number): any {
    const item: any = { name: "l", event: "press" };
    let undef = 0;
    for (let i = 0; i < n; i++) {
        if (item.mouse === undefined) undef++;
        item.mouse = i * 2;
    }
    console.log("loop", n, undef, item.mouse);
    return item;
}
function inlined(v: any): any {
    const item = key("mouse");
    item.mouse = v;
    return item;
}
function outlined(v: any): any {
    const item = bigKey("mouse", 40);
    item.mouse = v;
    return item;
}
function declaredToo(v: any): any {
    const item: any = { name: "d", event: "press" };
    item.event = "drag";
    item.mouse = v;
    item.event = item.event + "!";
    return item;
}
function overwrite(): any {
    const item: any = { name: "o", event: "press" };
    item.mouse = { big: [1, 2, 3] };
    item.mouse = 7;
    item.mouse = "s";
    return item;
}
function storesUndefined(): any {
    const item: any = { name: "u", event: "press" };
    item.mouse = undefined;
    return item;
}
function withMethod(): any {
    const item: any = { name: "m", event: () => 41 };
    item.mouse = 1;
    return item;
}
function twoKeys(first: boolean): any {
    const item: any = { name: "t", event: "press" };
    if (first) {
        item.alone = 1;
        item.mouse = 2;
    } else {
        item.mouse = 2;
        item.alone = 1;
    }
    return item;
}

show("late", late());
show("straight", straight({ x: 1, y: 2 }));
show("straight num", straight(3.5));
show("cond yes", conditional(true));
show("cond no", conditional(false));
show("loop 0", inLoop(0));
show("loop 3", inLoop(3));
show("inlined", inlined([1, 2]));
show("outlined", outlined([1, 2]));
show("declared", declaredToo(1));
show("overwrite", overwrite());
show("undefined", storesUndefined());
const wm = withMethod();
show("method", wm);
console.log(wm.event());
show("alone first", twoKeys(true));
show("mouse first", twoKeys(false));

// Delete, then add again: the key comes last.
const d = twoKeys(false);
delete d.mouse;
show("deleted", d);
d.mouse = 9;
show("re-added", d);
const e = straight(1);
delete e.name;
show("base deleted", e);
e.name = "back";
show("base back", e);

// Accessor on the object itself.
function accessor(): any {
    const item: any = { name: "g", event: "press" };
    let held = 0;
    Object.defineProperty(item, "mouse", {
        get() {
            return held + 1;
        },
        set(v) {
            held = v * 10;
        },
        enumerable: true,
        configurable: true,
    });
    item.mouse = 4;
    console.log("accessor", item.mouse, held);
    return item;
}
accessor();

// Integrity levels.
function attempt(tag: string, f: () => void): void {
    try {
        f();
        console.log(tag, "ok");
    } catch (err) {
        console.log(tag, (err as Error).constructor.name);
    }
}
attempt("frozen", () => {
    const item: any = { name: "f", event: "press" };
    Object.freeze(item);
    item.mouse = 1;
});
attempt("sealed", () => {
    const item: any = { name: "f", event: "press" };
    Object.seal(item);
    item.mouse = 1;
});
attempt("no extend", () => {
    const item: any = key("f");
    Object.preventExtensions(item);
    item.mouse = 1;
});
attempt("frozen overwrite", () => {
    const item: any = key("f");
    item.mouse = 1;
    Object.freeze(item);
    item.mouse = 2;
});

// An object that is a prototype, and a fill seen through it.
const base = late();
const child = Object.create(base);
console.log(child.mouse, "mouse" in child);
base.mouse = 5;
console.log(child.mouse, "mouse" in child, Object.keys(child).length);

// Many objects that hold fresh pointers across collections.
const kept: any[] = [];
for (let i = 0; i < 200000; i++) {
    const item: any = { name: "n" + (i & 7), event: "press" };
    item.mouse = { at: i, tail: [i] };
    if (i % 1000 === 0) kept.push(item);
}
let total = 0;
for (const k of kept) total += k.mouse.at + k.mouse.tail[0] + k.event.length;
console.log(kept.length, total);
