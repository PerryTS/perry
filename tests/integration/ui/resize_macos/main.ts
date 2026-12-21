// widgetSetOnResize on macOS (see run.sh). It prints one line per callback and quits.
import { App, VStack, Text, widgetSetHeight, widgetSetOnResize, widgetSetWidth } from "perry/ui";

const W = 400, H = 300;
const box = VStack(0, [Text("box")]);
widgetSetWidth(box, 120);
widgetSetHeight(box, 80);
const body = VStack(0, [box]);

// The stack stretches the box to its height, so only the width is checked.
widgetSetOnResize(box, (w) => console.log(`box ${Math.round(w)}`));
widgetSetOnResize(body, (w, h) => console.log(`body ${Math.round(w)} ${Math.round(h)}`));

setTimeout(() => widgetSetWidth(box, 200), 1000);
setTimeout(() => {
  console.log("done");
  process.exit(0);
}, 2500);

App({ title: "resize test", width: W, height: H, body });
