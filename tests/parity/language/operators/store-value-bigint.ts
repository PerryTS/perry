function put(view: any, key: number, text: string) {
    const result = (view[key] = text);
    if (typeof gc === "function") gc();
    console.log(result, typeof result, result === text, view[key]);
}
for (const view of [new BigInt64Array(1), new BigUint64Array(1)]) {
    put(view, 0, "123456789" + String(view.byteLength));
}
