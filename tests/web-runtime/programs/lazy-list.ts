import {
    App, VStack, HStack, Text, Button, ScrollView, scrollviewSetChild, State, LazyVStack,
    lazyvstackUpdate, lazyvstackSetRowHeight, lazyvstackSetScrollEndCallback,
    scrollviewSetOffset, widgetSetHeight,
} from "perry/ui";

let renders = 0;
const tick = State(0);
const list = LazyVStack(10000, (i: number) => {
    renders++;
    return HStack(8, [
        Text(`row ${i}`), Text(`tick ${tick.value}`),
        Button(`tap ${i}`, () => console.log(`tapped ${i}`)),
    ]);
});
widgetSetHeight(list, 220);

// Shorter than its viewport, so only growing can bring it to the end again.
let items = 2, pages = 0;
const short = LazyVStack(items, (i: number) => Text(`item ${i} of ${items}`));
widgetSetHeight(short, 220);
lazyvstackSetScrollEndCallback(short, () => {
    pages++;
    items += 4;
    lazyvstackUpdate(short, items);
    console.log(`page ${pages} items ${items}`);
}, 1);

// No height of its own: the ScrollView around it scrolls.
const outer = ScrollView();
scrollviewSetChild(outer, VStack(0, [Text("above"), LazyVStack(5000, (i: number) => Text(`nested ${i}`))]));
widgetSetHeight(outer, 150);

App({
    title: "lazy",
    width: 600,
    height: 900,
    body: VStack(4, [
        HStack(4, [
            Button("report", () => console.log(`renders ${renders}`)),
            Button("set", () => tick.set(tick.value + 1)),
            Button("middle", () => scrollviewSetOffset(list, 0, 44 * 5000)),
            Button("top", () => scrollviewSetOffset(list, 0, 0)),
            Button("tall", () => lazyvstackSetRowHeight(list, 110)),
            Button("three", () => lazyvstackUpdate(list, 3)),
        ]),
        list, short, outer,
    ]),
});
