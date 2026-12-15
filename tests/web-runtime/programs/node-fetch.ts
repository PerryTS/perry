console.log(process.stdout.isTTY === true);
console.clear();
async function show(label: string, go: () => Promise<Response>) {
    try {
        const response = await go();
        console.log(label, response.status, await response.text());
    } catch (error: any) {
        const cause = error.cause;
        console.log(label, error.name, error.message, cause?.message, cause?.code, cause?.syscall);
    }
}
const [served, closed, oversized, redirecting] = process.argv.slice(2);
await show("data", () => fetch("data:,inline"));
await show("spaced data", () => fetch(" data:,spaced"));
await show("relative", () => fetch("relative"));
await show("served", () => fetch(served));
await show("closed", () => fetch(closed));
await show("oversized", () => fetch(oversized));
await show("credentials", () => fetch("http://user:pass@127.0.0.1:1/"));
await show("bad port", () => fetch("http://127.0.0.1:6666/"));
await show("TRACE", () => fetch(served, { method: "TRACE" }));
await show("scheme", () => fetch("ftp://127.0.0.1:1/"));
await show("redirect error", () => fetch(redirecting, { redirect: "error" }));
await show("redirect limit", () => fetch(redirecting));
