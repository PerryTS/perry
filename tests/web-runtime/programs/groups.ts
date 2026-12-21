import {
    App, VStack, HStack, Text, Button, State, ForEach,
    VStackWithInsets, HStackWithInsets, LazyVStack, lazyvstackUpdate,
    NavStack, navstackPush, navstackPop, SplitView, splitViewAddChild,
    ScrollView, scrollviewSetChild, scrollviewSetOffset, scrollviewScrollTo, scrollviewGetOffset,
    widgetAddChild, widgetAddChildAt, widgetClearChildren, widgetRemoveChild, widgetReorderChild,
    widgetAnimateOpacity, widgetAnimatePosition, widgetSetHeight,
    textSetNumberOfLines, textSetTextAlignment, textSetLetterSpacing,
    buttonSetTitle, buttonSetTextColor, setText, showToast,
    widgetSetAccessibilityRole, widgetSetAccessibilityValue, widgetSetAccessibilityHint,
    widgetSetAccessibilityHidden, widgetSetAccessibilityIdentifier, accessibilityAnnounce,
} from "perry/ui";

const rows = State<string[]>(["a"]);
const count = State(1);

const list = VStack(4, []);
widgetAddChild(list, Text("two"));
widgetAddChildAt(list, Text("one"), 0);
const gone = Text("gone");
widgetAddChild(list, gone);
widgetAddChild(list, Text("three"));
widgetRemoveChild(list, gone);
widgetReorderChild(list, 2, 0);
const emptied = VStack(4, [Text("never")]);
widgetClearChildren(emptied);

const nav = NavStack();
widgetAddChild(nav, Text("Home"));

const lazy = LazyVStack(2, (i: number) => Text(`lazy ${i}`));
widgetSetHeight(lazy, 132);

const split = SplitView();
splitViewAddChild(split, Text("left"));
splitViewAddChild(split, Text("right"));

const scroll = ScrollView();
const tall = Text("tall");
widgetSetHeight(tall, 500);
scrollviewSetChild(scroll, VStack(0, [tall]));
widgetSetHeight(scroll, 50);

const styled = Text("styled", "styled-id");
textSetNumberOfLines(styled, 2);
textSetTextAlignment(styled, 2);
textSetLetterSpacing(styled, 3);
widgetSetAccessibilityRole(styled, "link");
widgetSetAccessibilityValue(styled, "3 of 5");
widgetSetAccessibilityHint(styled, "Opens the page");
widgetSetAccessibilityIdentifier(styled, "go-label");
const moved = Text("moved");
widgetSetAccessibilityHidden(moved, 1);
const renamed = Button("before", () => {});
buttonSetTitle(renamed, "after");
buttonSetTextColor(renamed, 1, 0, 0, 1);

App({
    title: "groups",
    width: 600,
    height: 600,
    body: VStack(4, [
        Button("add row", () => {
            rows.set([...rows.value, "row " + rows.value.length]);
            count.set(count.value + 1);
        }),
        ForEach(count, (i: number) => Text(rows.value[i])),
        VStackWithInsets(2, 1, 2, 3, 4),
        HStackWithInsets(2, 4, 3, 2, 1),
        list, emptied, nav, lazy, split, scroll, styled, moved, renamed,
        Button("push", () => navstackPush(nav, Text("Details"), "Details")),
        Button("pop", () => navstackPop(nav)),
        Button("grow", () => lazyvstackUpdate(lazy, 3)),
        Button("move", () => {
            widgetAnimatePosition(moved, 10, 20, 0.05);
            widgetAnimateOpacity(moved, 0.5, 0.05);
        }),
        Button("scroll", () => {
            const offsets = [];
            scrollviewSetOffset(scroll, 0, 40);
            offsets.push(scrollviewGetOffset(scroll));
            scrollviewScrollTo(scroll, 0, 20);
            offsets.push(scrollviewGetOffset(scroll));
            // The form that predates `x`.
            // @ts-expect-error
            scrollviewSetOffset(scroll, 30);
            offsets.push(scrollviewGetOffset(scroll));
            setText("styled-id", "offsets " + offsets.join());
            showToast("toasted");
            accessibilityAnnounce("spoken");
        }),
    ]),
});
