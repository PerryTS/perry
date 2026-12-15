import { App, VStack, HStack, Text, Button, TextField, State, ForEach } from "perry/ui"

type Item = { id: number; label: string }
const items = State<Item[]>([
    { id: 1, label: "a" },
    { id: 2, label: "b" },
    { id: 3, label: "c" },
])
const words = State<string[]>(["x", "y"])
const objects = State<Item[]>([])
const extra = State<number>(0)
const first = { id: 1, label: "o1" }
const second = { id: 2, label: "o2" }
objects.set([first, second])
let next = 4

const set = (list: Item[]) => {
    try {
        items.set(list)
    } catch (e) {
        console.log("caught " + (e as Error).message)
    }
}

App({
    title: "keyed",
    width: 400,
    height: 600,
    body: VStack(8, [
        VStack(4, [
            ForEach(
                items,
                (it: Item) => {
                    if (it.id < 0) throw new Error("key")
                    return it.id
                },
                (item: State<Item>, index: State<number>) => {
                    console.log("render " + item.value.label)
                    if (item.value.label === "boom") throw new Error("render")
                    return HStack(4, [
                        Text(`item ${index.value}:${item.value.label}`),
                        TextField("row", (_v: string) => {}),
                    ])
                },
            ),
        ]),
        VStack(4, [
            ForEach(
                words,
                (w: string) => w,
                (w: State<string>, index: State<number>) => {
                    extra.set(extra.value + 1)
                    return Text(`word ${index.value}:${w.value}`)
                },
            ),
        ]),
        VStack(4, [
            ForEach(
                objects,
                (o: Item) => o,
                (o: State<Item>) => Text(`object ${o.value.label}`),
            ),
        ]),
        Text(`renders ${extra.value}`),
        Button("append", () => set([...items.value, { id: next++, label: "n" + next }])),
        Button("delete first", () => set(items.value.slice(1))),
        Button("insert middle", () => {
            const copy = items.value.slice()
            copy.splice(1, 0, { id: next++, label: "m" + next })
            set(copy)
        }),
        Button("last first", () => set([items.value[items.value.length - 1], ...items.value.slice(0, -1)])),
        Button("reverse", () => set(items.value.slice().reverse())),
        Button("replace all", () => set([{ id: 10, label: "r1" }, { id: 11, label: "r2" }])),
        Button("empty", () => set([])),
        Button("rename b", () =>
            set(items.value.map((it) => (it.id === 2 ? { id: 2, label: "B" } : it))),
        ),
        Button("throw key", () => set([...items.value, { id: -1, label: "bad" }])),
        Button("throw render", () => set([...items.value, { id: next++, label: "boom" }])),
        Button("words", () => words.set(["y", "z", "x"])),
        Button("objects", () => objects.set([second, first])),
    ]),
})
