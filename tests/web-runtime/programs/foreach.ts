import { App, VStack, Text, Button, State, ForEach } from "perry/ui"
const names = State(["Apple", "Banana", "Cherry"])
const count = State(2)
App({
    title: "ForEach", width: 400, height: 300,
    body: VStack(16, [
        ForEach(count, (i: number) => Text(`${i + 1}. ${names.value[i]}`)),
        ForEach(count, (i: number) => Text(`again ${i}`)),
        Button("More", () => count.set(count.value + 1)),
        Button("Reset", () => count.set(0)),
    ]),
})
