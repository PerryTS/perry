import { App, Button, VStack, clipboardRead } from "perry/ui"

declare function host_keep(fn: (n: number) => number): void;
declare function host_map(items: number[], fn: (n: number) => number): string;

// The page calls this while the program waits on a clipboard read.
host_keep((n: number) => {
    if (n === 0) process.exit(6);
    if (n < 0) console.log("read " + clipboardRead());
    console.log("called " + n);
    return n * 2;
});

App({
    title: "suspended",
    width: 200,
    height: 100,
    body: VStack(8, [Button("paste", () => {
        const text = clipboardRead();
        // The first import after the stack resumed.
        console.log("paste=" + text + " " + host_map([1, 2], n => n * 2));
    })]),
})
