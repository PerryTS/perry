import { App, VStack, Text, Button, State, stateBindVisibility } from "perry/ui"
const flag = State(0)
const yes = VStack(4, [Text("Yes")])
const no = Text("No")
const extra = Text("Extra")
stateBindVisibility(flag, yes, no)
stateBindVisibility(flag, extra, 0)
App({
    title: "Visibility", width: 400, height: 300,
    body: VStack(16, [
        yes, no, extra,
        Button("Flip", () => flag.set(1 - flag.value)),
    ]),
})
