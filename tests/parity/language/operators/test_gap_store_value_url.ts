function put(url: URL, value: any) {
    const result = (url.pathname = value);
    console.log(result === value, result.id, url.pathname);
}
const url = new URL("https://example.org/old");
put(url, {
    id: 13,
    toString() {
        const path = [];
        for (let i = 0; i < 2048; i++) path.push({ i });
        if (typeof gc === "function") gc();
        return "/next" + path.length;
    }
});
