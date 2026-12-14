// ScrollView content swapped out and restored.
import { App, VStack, Text, Button, State, ScrollView, scrollviewSetChild, TextField, stateBindTextfield } from "perry/ui"

const count = State(0)
const draft = State("")
const scroll = ScrollView()
const field = TextField("draft", (value: string) => draft.set(value))
stateBindTextfield(draft, field)
const first = VStack(0, [Button("press", () => count.set(count.value + 1)), field])
const second = VStack(0, [Text("other")])
scrollviewSetChild(scroll, first)

App({
    title: "swap",
    width: 400,
    height: 300,
    body: VStack(8, [
        scroll,
        Button("swap", () => scrollviewSetChild(scroll, second)),
        Button("write", () => draft.set("written while away")),
        Button("restore", () => scrollviewSetChild(scroll, first)),
        Text(`count=${count.value}`),
    ]),
})
