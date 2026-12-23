let calls = 0;
function lengthValue(): any {
    return {
        id: 23,
        valueOf() {
            const values = [];
            for (let i = 0; i < 2048; i++) values.push({ i });
            if (typeof gc === "function") gc();
            calls++;
            return values[1].i;
        }
    };
}
function put(a: any[]) {
    const first = (a.length = lengthValue());
    console.log(first.id, a.length, calls);
    a.push(2, 3);
    const second = (a["length"] = lengthValue());
    console.log(second.id, a.length, calls);
}
put([1, 2, 3]);
