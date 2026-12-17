import { App, Text, VStack } from "perry/ui";

// Not a literal: the angle reaches the page as a run-time value.
const turn = Number("270");
App({ title: "Gradient", width: 320, height: 400, body: VStack(8, [
  Text("0", { gradient: { angle: 0, stops: ["#ff0000", "#0000ff"] } }),
  Text("45", { gradient: { angle: 45, stops: ["#ff0000", "#0000ff"] } }),
  Text("90", { gradient: { angle: 90, stops: ["#ff0000", "#0000ff"] } }),
  Text("180", { gradient: { angle: 180, stops: ["#ff0000", "#0000ff"] } }),
  Text("270", { gradient: { angle: turn, stops: ["#ff0000", "#0000ff"] } }),
  Text("-90", { gradient: { angle: -90, stops: ["#ff0000", "#0000ff"] } }),
  Text("450", { gradient: { angle: 450, stops: ["#ff0000", "#0000ff"] } }),
]) });
