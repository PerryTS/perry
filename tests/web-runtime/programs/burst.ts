import { App, VStack, Text, Slider, Button, TextField, State } from "perry/ui";
const level = State(0);
const clicks = State(0);
App({ title: "Burst", width: 400, height: 300, body: VStack(6, [
    Slider(0, 1000, (v: number) => {
        const start = Date.now();
        while (Date.now() - start < 1) {}
        console.log("slider", v);
        Promise.resolve().then(() => console.log("micro", v));
        level.set(v);
    }),
    Button("Click", () => {
        console.log("click");
        queueMicrotask(() => console.log("micro click"));
        clicks.set(clicks.value + 1);
    }),
    TextField("Note", (v: string) => console.log("typed", v)),
    Text(`Value: ${level.value}`), Text(`Clicks: ${clicks.value}`)
]) });
