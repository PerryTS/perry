let seen: any;
const owner: any = {
    id: 11,
    set named(v: any) {
        const a = [];
        for (let i = 0; i < 2048; i++) a.push({ i });
        if (typeof gc === "function") gc();
        seen = v;
        this.id += a.length;
    }
};
function put(a: any[], k: string) {
    const result = (a[k] = { n: 9 });
    console.log(result === seen, result.n, a === owner, (a as any).id);
}
put(owner, "named");
