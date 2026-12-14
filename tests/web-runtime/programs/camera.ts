import {
    App, Button, CameraView, HStack, VStack,
    cameraFreeze, cameraSampleColor, cameraSetOnTap, cameraStart, cameraStop, cameraUnfreeze,
} from "perry/ui"

const camera = CameraView()
const hex = (rgb: number) => rgb < 0 ? "none" : rgb.toString(16).padStart(6, "0")
console.log(`before ${cameraSampleColor(0.5, 0.5)}`)
const onTap = (x: number, y: number) => console.log(`tap ${x.toFixed(1)} ${y.toFixed(1)} ${hex(cameraSampleColor(x, y))}`)
cameraSetOnTap(camera, onTap)

App({
    title: "camera", width: 400, height: 500,
    body: VStack(8, [
        camera,
        HStack(8, [
            Button("start", () => cameraStart(camera)),
            Button("stop", () => cameraStop(camera)),
            Button("freeze", () => cameraFreeze(camera)),
            Button("unfreeze", () => cameraUnfreeze(camera)),
            Button("retap", () => {
                cameraSetOnTap(camera, null as any)
                cameraSetOnTap(camera, onTap)
            }),
            Button("sample", () => console.log(`sample ${hex(cameraSampleColor(0.5, 0.5))}`)),
        ]),
    ]),
})
