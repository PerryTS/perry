setTimeout(() => console.log("timer while fetching"), 20);
const response = await fetch("data.json", {
    method: "POST",
    headers: { "x-perry": "yes" },
    body: "ping",
});
console.log(response.status, response.ok, response.headers.get("content-type"));
console.log((await response.json()).name);

const abort = new AbortController();
setTimeout(() => abort.abort(), 20);
try {
    await fetch("never", { signal: abort.signal });
} catch (error) {
    console.log((error as Error).name);
}
try {
    await fetch("offline");
} catch (error) {
    // A browser names no system error.
    console.log((error as Error).message, (error as any).cause.code);
}
console.log(await (await fetch("data:,inline")).text());
