let hits = 0;
let children: any[] = [];
export function opsHits(): number { return hits; }
export function tell(tag: string, o: any, err: string): void {
    console.log(tag, err, "mouse" in o, Object.keys(o).join(), JSON.stringify(o), Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o), children.length ? String(children[0].mouse) : "-");
    children = [];
}
export function asProto(o: any): void {
    const c: any = Object.create(o);
    if (c.mouse !== undefined) hits++;
    children.push(c);
}
export function reproto(o: any): void {
    Object.setPrototypeOf(o, { set mouse(v: any) { hits += 1000; } });
}
export function prevent(o: any): void { Object.preventExtensions(o); }
export function seal(o: any): void { Object.seal(o); }
export function freeze(o: any): void { Object.freeze(o); }
