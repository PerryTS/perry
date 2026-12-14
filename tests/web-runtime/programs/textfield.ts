import { App, VStack, TextField, Button, State, stateBindTextfield } from "perry/ui";
const text = State("start");
const field = TextField("Name", (value: string) => {
    console.log("typed", value);
    if (value === "up") text.set("UP");
});
stateBindTextfield(text, field);
App({ title: "Text", width: 400, height: 200, body: VStack(8, [
    field,
    Button("Set", () => { console.log("state", text.value); text.set("sét 🦀"); })
]) });
