import { App, Button, Canvas, VStack, loadImage } from "perry/ui"

const canvas = Canvas(200, 100)
canvas.setFillColor(1, 0, 0, 1)
canvas.fillRect(0, 0, 20, 20)
canvas.setStrokeColor(0, 0, 1, 1)
canvas.setLineWidth(4)
canvas.strokeRect(30, 4, 20, 20)
canvas.fillRect(60, 0, 20, 20)
canvas.clearRect(65, 5, 10, 10)

// A horizontal gradient drawn before the canvas is attached.
canvas.beginPath()
canvas.moveTo(0, 90)
canvas.lineTo(200, 90)
canvas.fillGradient(1, 0, 0, 1, 0, 0, 1, 1, 1)

// An arc's disc, and the area under a line.
canvas.setFillColor(0, 1, 0, 1)
canvas.beginPath()
canvas.arc(100, 20, 10, 0, Math.PI * 2)
canvas.fill()
canvas.beginPath()
canvas.moveTo(0, 60)
canvas.lineTo(50, 60)
canvas.fillGradient(0, 0, 1, 1, 0, 0, 1, 1, 0)
// The gradient leaves the path and the fill color alone.
canvas.lineTo(50, 50)
canvas.stroke()
canvas.fillRect(120, 0, 10, 10)

canvas.setFont("bold 20px sans-serif")
canvas.setFillColor(0, 0, 0, 1)
canvas.fillText("H", 140, 20)

const image = await loadImage("data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAD0lEQVR4nGNg+M+AQMRxAJ6jD/Flt2QIAAAAAElFTkSuQmCC")
console.log(`image ${image.width}x${image.height} ${image.ready}`)
canvas.drawImage(image, 150, 40)
canvas.drawImage(image, 160, 40, 20, 20)
canvas.drawImage(image, 0, 0, 2, 2, 184, 40, 8, 8)
loadImage("data:image/png;base64,AAAA").catch(() => console.log("image rejected"))

const more = Button("more", () => {
    canvas.setFillColor(1, 0, 1, 1)
    canvas.fillRect(0, 80, 10, 10)
})

App({ title: "canvas", width: 300, height: 200, body: VStack(8, [canvas, more]) })
