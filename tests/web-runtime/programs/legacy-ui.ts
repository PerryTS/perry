// #15459: a perry/ui call the web runtime implements takes effect (a perry/ui
// call it lacks stops the link with an undefined symbol instead).
import { App, VStack, Text, widgetSetTooltip } from "perry/ui";
const label = Text("hello");
widgetSetTooltip(label, "tip");
App({ title: "tooltip", width: 200, height: 100, body: VStack(4, [label]) });
console.log("ok");
