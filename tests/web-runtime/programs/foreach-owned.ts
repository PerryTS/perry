import { App, VStack, Text, Button, State, ForEach, stateOnChange } from "perry/ui"

const outer = State(0)
const items = State<number[]>([1, 2, 3])
const count = State(2)
const nested = State<number[]>([1])
const other = State(0)
const wraps = State(1)
const deep = State<number[]>([1, 2])
const wraps2 = State(0)
const deep2 = State<number[]>([1])
let armed = true
const self = State(0)
let resets = false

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
        // A keyed ForEach whose first paint throws, inside a count row.
        ForEach(wraps2, (w: number) =>
            VStack(0, [
                ForEach(
                    deep2,
                    (n: number) => n,
                    (n: State<number>) => {
                        console.log("r2 " + n.value)
                        if (armed) {
                            armed = false
                            throw new Error("first paint")
                        }
                        return Text(`r2 ${n.value}`)
                    },
                ),
            ]),
        ),
        // A row that sets its own count while it renders replaces the pass that is still running.
        ForEach(self, (i: number) => {
            if (resets) {
                resets = false
                self.set(0)
            }
            stateOnChange(other, () => console.log("self " + i))
            return Text(`self ${i}`)
        }),
        Button("grow self", () => {
            resets = true
            self.set(3)
        }),
        Button("show wrap2", () => {
            try {
                wraps2.set(1)
            } catch (e) {
                console.log("caught wrap2")
            }
        }),
        Button("hide wrap2", () => wraps2.set(0)),
        Button("bump deep2", () => deep2.set([5])),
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
