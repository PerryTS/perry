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
// Not sent: a blocked port is refused as Node refuses it, with no system code.
try {
    await fetch("http://localhost:6666/");
} catch (error) {
    const cause = (error as any).cause;
    console.log(cause.message, cause.code);
}
// A scheme the browser knows is the browser's to answer.
try {
    await fetch("perry-custom:x");
} catch (error) {
    console.log((error as any).cause.code);
}
