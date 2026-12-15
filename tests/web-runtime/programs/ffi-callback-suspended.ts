import { App, Button, VStack, clipboardRead } from "perry/ui"

declare function host_keep(fn: (n: number) => number): void;

// The page calls this while the program waits on a clipboard read.
host_keep((n: number) => {
    console.log("called " + n);
    return n * 2;
});

App({
    title: "suspended",
    width: 200,
    height: 100,
    body: VStack(8, [Button("paste", () => console.log("paste=" + clipboardRead()))]),
})
