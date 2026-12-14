import {
    App, BloomView, Button, DatePicker, Disclosure, Image, Label, ProgressView, RadioGroup, Slider, State, Text,
    TextArea, TextField, Toggle, VStack, WheelPicker,
    datePickerGetSelectedDate, datePickerSetDate, pickerAddItem, pickerGetSelected, pickerSetSelected, Picker,
    progressviewSetValue, radioGroupAddItem, radioGroupGetSelected, radioGroupSetSelected, stateBindSlider,
    stateBindToggle, textareaGetString, textareaSetString, textfieldSetInputType, toggleSetState,
    wheelPickerAddItem, wheelPickerGetSelected, wheelPickerSetSelected, widgetAddChild,
} from "perry/ui";

const picker = Picker(index => console.log("picker", index));
const wheel = WheelPicker(index => console.log("wheel", index));
const radio = RadioGroup(index => console.log("radio", index));
console.log("empty", pickerGetSelected(picker), wheelPickerGetSelected(wheel), radioGroupGetSelected(radio));
for (const name of ["one", "two", "three"]) {
    pickerAddItem(picker, name);
    wheelPickerAddItem(wheel, name);
    radioGroupAddItem(radio, name);
}
const picked = () => console.log("picked", pickerGetSelected(picker), wheelPickerGetSelected(wheel),
    radioGroupGetSelected(radio));
picked();

const date = DatePicker(2025, 3, iso => console.log("date", iso));
console.log("start", datePickerGetSelectedDate(date));
const early = DatePicker(25, 3, () => {});
console.log("early", datePickerGetSelectedDate(early));
datePickerSetDate(early, 99, 13, 1);
console.log("rolled", datePickerGetSelectedDate(early));

const disclosure = Disclosure("More");
widgetAddChild(disclosure, Text("inside"));
const field = TextField("", () => {});
textfieldSetInputType(field, "email");

const area = TextArea("notes", text => console.log("typed", text));
console.log("area", JSON.stringify(textareaGetString(area)));

const progress = ProgressView();
const toggle = Toggle("switch", on => console.log("toggled", on));
const slider = Slider(0, 10, value => console.log("slid", value));
const level = State(0);
const on = State(false);
stateBindSlider(level, slider);
stateBindToggle(on, toggle);

App({ title: "forms", width: 400, height: 600, body: VStack(4, [
    picker, wheel, radio, date, disclosure, Label("Your name", field), field, area, progress, toggle, slider,
    Image("pixel.png", "A dot"), Image("pixel.png", ""), BloomView(120, 80),
    Button("select", () => {
        pickerSetSelected(picker, 2);
        wheelPickerSetSelected(wheel, 1);
        radioGroupSetSelected(radio, 2);
        picked();
    }),
    Button("redate", () => {
        datePickerSetDate(date, 2024, 13, 31);
        console.log("set", datePickerGetSelectedDate(date));
    }),
    Button("write", () => {
        textareaSetString(area, "line one\nline two");
        console.log("area", JSON.stringify(textareaGetString(area)));
    }),
    Button("progress", () => progressviewSetValue(progress, 0.25)),
    Button("states", () => { level.set(7); on.set(true); }),
    Button("check", () => toggleSetState(toggle, true)),
    Button("uncheck", () => toggleSetState(toggle, false)),
]) });
