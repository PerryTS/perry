    import { App, VStack, HStack, Text, Button, State, Spacer, Divider, Toggle, Slider, TextField,
        stateBindVisibility, stateBindTextfield, textSetString, textSetFontSize, textSetColor,
        setPadding, widgetSetMaxWidth, widgetSetBackgroundColor, widgetAddChild } from "perry/ui";
    const level = State(3);
    const on = State(false);
    const note = State("");
    const label = Text(`Level: ${level.value}`);
    textSetFontSize(label, 20);
    textSetColor(label, 0.1, 0.1, 0.1, 1);
    const toggled = Text("Toggle: unset");
    const echo = Text("Note: unset");
    const shown = Text("Shown");
    const hidden = Text("Hidden");
    stateBindVisibility(on, shown, hidden);
    const field = TextField("Note", (v: string) => textSetString(echo, `Note: ${v}`));
    stateBindTextfield(note, field);
    const body = VStack(8, [label,
        Slider(0, 10, (v: number) => level.set(v - 1)),
        Toggle("Visible", (v: boolean) => { on.set(v); textSetString(toggled, `Toggle: ${v}`); }),
        field, echo, toggled, shown, hidden,
        HStack(8, [Spacer(), Button("Fill", () => note.set("bound"), { color: "#ff0000", borderRadius: 4 })]),
    ], { padding: 8, backgroundColor: { r: 1, g: 1, b: 1, a: 1 } });
    widgetAddChild(body, Divider());
    setPadding(body, 16);
    widgetSetMaxWidth(body, 640);
    widgetSetBackgroundColor(body, 1, 1, 1, 1);
    App({ title: "Test", body });
