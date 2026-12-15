import { App, VStack, Text, State, ForEach } from "perry/ui"

const items = State<string[]>(["a", "b", "c"])

App({
    title: "keyed",
    width: 300,
    height: 300,
    body: VStack(4, [ForEach(items, (item: string) => item, (item: State<string>) => Text(item.value))]),
})
