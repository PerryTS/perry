import { App, VStack, Text, Button, State, ForEach, stateOnChange } from "perry/ui"

const outer = State(0)
const items = State<number[]>([1, 2, 3])
const count = State(2)
const nested = State<number[]>([1])
const other = State(0)
const wraps = State(1)
const deep = State<number[]>([1, 2])

// First on `outer`, so it runs while the rows' listeners are still to come.
stateOnChange(outer, () => {
    if (outer.value === 1) items.set([1, 3])
})

App({
    title: "owned",
    width: 300,
    height: 400,
    body: VStack(4, [
        ForEach(
            items,
            (n: number) => n,
            (n: State<number>) => {
                const id = n.value
                stateOnChange(outer, () => console.log("key " + id))
                return Text(`key ${id} v${outer.value}`)
            },
        ),
        ForEach(count, (i: number) => {
            stateOnChange(outer, () => console.log("count " + i))
            return Text(`count ${i} v${outer.value}`)
        }),
        ForEach(
            nested,
            (n: number) => n,
            (n: State<number>) =>
                VStack(0, [
                    ForEach(count, (i: number) => {
                        stateOnChange(outer, () => console.log("inner " + i))
                        return Text(`inner ${i}`)
                    }),
                ]),
        ),
        // A keyed ForEach inside a count row.
        ForEach(wraps, (w: number) =>
            VStack(0, [
                ForEach(
                    deep,
                    (n: number) => n,
                    (n: State<number>) => {
                        const id = n.value
                        stateOnChange(other, () => console.log("deep " + id))
                        return Text(`deep ${id}`)
                    },
                ),
            ]),
        ),
        Button("bump other", () => other.set(other.value + 1)),
        Button("drop wrap", () => wraps.set(0)),
        Button("redo wrap", () => wraps.set(1)),
        Button("bump", () => outer.set(outer.value + 1)),
        Button("drop key 2", () => items.set([1, 3])),
        Button("drop nested", () => nested.set([])),
        Button("rerender count", () => count.set(count.value === 2 ? 1 : 2)),
        Button("cycle", () => {
            for (let i = 0; i < 1000; i++) {
                items.set([7])
                items.set([1, 3])
                count.set(1)
                count.set(2)
            }
        }),
    ]),
})
