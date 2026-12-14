import {
    App, Button, CameraView, HStack, VStack,
    cameraFreeze, cameraSampleColor, cameraSetOnTap, cameraStart, cameraStop, cameraUnfreeze,
    cameraRegisterFrameCallback, cameraUnregisterFrameCallback,
} from "perry/ui"

const camera = CameraView()
const hex = (rgb: number) => rgb < 0 ? "none" : rgb.toString(16).padStart(6, "0")
console.log(`before ${cameraSampleColor(0.5, 0.5)}`)
const onTap = (x: number, y: number) => console.log(`tap ${x.toFixed(1)} ${y.toFixed(1)} ${hex(cameraSampleColor(x, y))}`)
cameraSetOnTap(camera, onTap)

let shade = ""
const onFrame = (data: Uint8Array, width: number, height: number) => {
    const rgb = [data[0], data[1], data[2]].map(channel => channel > 127 ? 1 : 0).join("")
    if (rgb === shade) return
    shade = rgb
    console.log(`frame ${width}x${height} ${data.length} ${rgb} ${data instanceof Uint8Array}`)
}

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
        HStack(8, [
            Button("frames", () => cameraRegisterFrameCallback(camera, onFrame)),
            Button("no frames", () => {
                shade = ""
                cameraUnregisterFrameCallback(camera)
            }),
        ]),
    ]),
})
