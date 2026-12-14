import { App, VStack, HStack, Spacer, Text, Button, State } from "perry/ui"
const count = State(4)
App({
  title: "Nested", width: 550, height: 400,
  body: VStack(7, [
    Text("Start"),
    HStack(5, [
      Text("A"),
      Spacer(),
      Text(`Total: ${count.value}`),
      Spacer(),
      Button("Add", () => count.set(count.value + 3)),
    ]),
    HStack(0, [Text("Zero"), Text("Gap")]),
    Text("End"),
  ]),
})
