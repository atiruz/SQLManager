// Dibuja el fondo de la ventana del .dmg: flecha e instrucciones.
// Uso: swift assets/fondo-dmg.swift SALIDA.png ESCALA
import AppKit

let args = CommandLine.arguments
let scale = CGFloat(Double(args[2]) ?? 1)
let size = NSSize(width: 640, height: 420)
let bitmap = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: Int(size.width * scale), pixelsHigh: Int(size.height * scale),
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
bitmap.size = size
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)

func color(_ hex: Int) -> NSColor {
    NSColor(red: CGFloat((hex >> 16) & 255) / 255, green: CGFloat((hex >> 8) & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: 1)
}
/// Texto centrado; `top` se mide desde arriba, como en el Finder.
func text(_ value: String, top: CGFloat, points: CGFloat, weight: NSFont.Weight, hex: Int) {
    let style = NSMutableParagraphStyle()
    style.alignment = .center
    let attributes: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: points, weight: weight), .foregroundColor: color(hex), .paragraphStyle: style,
    ]
    let height = points * 1.5
    (value as NSString).draw(in: NSRect(x: 0, y: size.height - top - height, width: size.width, height: height), withAttributes: attributes)
}

NSGradient(starting: color(0xFFFFFF), ending: color(0xE3ECF7))!.draw(in: NSRect(origin: .zero, size: size), angle: -90)
text("Instalar SQLManager", top: 28, points: 24, weight: .bold, hex: 0x14366B)
text("Arrastre SQLManager a la carpeta Aplicaciones", top: 66, points: 14, weight: .regular, hex: 0x3A4A63)

// Flecha entre los dos iconos (centrados a 200 puntos desde arriba).
let y = size.height - 200
let arrow = NSBezierPath()
arrow.move(to: NSPoint(x: 260, y: y + 9))
arrow.line(to: NSPoint(x: 344, y: y + 9))
arrow.line(to: NSPoint(x: 344, y: y + 24))
arrow.line(to: NSPoint(x: 382, y: y))
arrow.line(to: NSPoint(x: 344, y: y - 24))
arrow.line(to: NSPoint(x: 344, y: y - 9))
arrow.line(to: NSPoint(x: 260, y: y - 9))
arrow.close()
color(0x2F6BC0).setFill()
arrow.fill()

text("Si macOS no la deja abrir la primera vez:", top: 320, points: 12, weight: .semibold, hex: 0x3A4A63)
text("Ajustes del Sistema → Privacidad y seguridad → «Abrir igualmente»", top: 340, points: 12, weight: .regular, hex: 0x3A4A63)
text("Aplicación hecha por Victor Rommel Zurita", top: 384, points: 10, weight: .regular, hex: 0x7A879C)

NSGraphicsContext.restoreGraphicsState()
try! bitmap.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: args[1]))
