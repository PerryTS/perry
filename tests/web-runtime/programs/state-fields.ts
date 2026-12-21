import { App, Button, State, Text, VStack, stateOnChange } from "perry/ui"

interface Model { count: State<number> }
const model: Model = { count: State(5) }
class Holder {
    count = State(7)
    read() { return this.count.value }
}
const holder = new Holder()
const list = [State(1), State(2)]
const map = new Map<string, State<number>>([["a", State(3)]])
let later: State<number>
const untyped: any = { state: State("x") }

App({
    title: "State fields", width: 400, height: 300,
    body: VStack(16, [
        Text("ready"),
        Button("Run", () => {
            later = State(9)
            const read = () => [model.count.value, holder.read(), list[1].value, map.get("a")!.value, later.value, untyped.state.value]
            console.log(JSON.stringify(read()))
            const seen: number[] = []
            stateOnChange(model.count, (value: number) => { seen.push(value) })
            model.count.set(6)
            holder.count.set(8)
            list[1].set(22)
            map.get("a")!.set(33)
            later.set(10)
            untyped.state.set("y")
            console.log(JSON.stringify(read()), JSON.stringify(seen), list[0].value)
            console.log(typeof untyped.state.set, typeof untyped.state.size)
            try {
                untyped.state.fly()
            } catch (error) {
                console.log(String(error))
            }
        }),
    ]),
})
