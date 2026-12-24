let seen: any;
function make(): any {
    return {
        id: 19,
        toString() {
            seen = this;
            const path = [];
            for (let i = 0; i < 2048; i++) path.push({ i });
            if (typeof gc === "function") gc();
            return "/next" + path.length;
        }
    };
}
function put(url: URL) {
    return (url.pathname = make());
}
const url = new URL("https://example.org/old");
const result = put(url);
console.log(result === seen, result.id, url.pathname);
