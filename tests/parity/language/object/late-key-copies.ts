// Copies of an object literal whose class reserves a slot for a late key, made
// with and without the key, then given the key.
function make(withKey: boolean): any {
    const o: any = { name: "a", event: "press" };
    if (withKey) o.mouse = { x: 1 };
    return o;
}
const ways: Record<string, (o: any) => any> = {
    spread: (o) => ({ ...o }),
    spreadMore: (o) => ({ ...o, last: 1 }),
    spreadLead: (o) => ({ first: 0, ...o }),
    clone: (o) => structuredClone(o),
    assign: (o) => Object.assign({}, o),
    assignSame: (o) => Object.assign({ name: "z", event: "z" }, o),
    json: (o) => JSON.parse(JSON.stringify(o)),
    entries: (o) => Object.fromEntries(Object.entries(o)),
    create: (o) => Object.create(o),
    createAssign: (o) => Object.assign(Object.create({ p: 1 }), o),
};
function addTo(o: any, v: any): void {
    o.mouse = v;
}
for (const way of Object.keys(ways)) {
    for (const withKey of [false, true]) {
        const source = make(withKey);
        const copies: any[] = [];
        for (let i = 0; i < 64; i++) copies.push(ways[way](source));
        const before = [copies[5].mouse === undefined, "mouse" in copies[5], Object.keys(copies[5]).join()];
        for (let i = 0; i < 64; i++) addTo(copies[i], { at: i, pad: [i] });
        let bad = 0;
        for (let i = 0; i < 64; i++) if (copies[i].mouse.at !== i || copies[i].mouse.pad[0] !== i || copies[i].event !== "press") bad++;
        console.log(way, withKey, before.join(" "), Object.keys(copies[7]).join(), JSON.stringify(copies[7]), JSON.stringify(source), bad);
    }
}
