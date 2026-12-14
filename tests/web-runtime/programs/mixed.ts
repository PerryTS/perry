import { App, VStack, Text, Toggle, Slider, Button, State, stateBindVisibility } from "perry/ui";
const enabled = State(false);
const level = State(-2);
const total = State(0);
const on = Text("ON");
const off = Text("OFF");
stateBindVisibility(enabled, on, off);
App({ title: "Mixed", width: 400, height: 300, body: VStack(6, [
    Toggle("Visible", (v: boolean) => { console.log("toggle", typeof v, v); enabled.set(v); }),
    Slider(-2, 0, (v: number) => { console.log("slider", typeof v, v); level.set(v); }),
    Button("Record", () => {
        console.log("record", enabled.value, level.value);
        total.set(total.value + 1);
    }),
    Text(`Recorded: ${total.value}`), on, off
]) });
