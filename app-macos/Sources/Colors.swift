import SwiftUI

/// Colores para distinguir, por ejemplo, producción de pruebas. El orden es el
/// que se guarda en la configuración.
let markColors: [(name: String, color: Color)] = [
    (L("Rojo"), Color(red: 220 / 255, green: 68 / 255, blue: 68 / 255)),
    (L("Naranja"), Color(red: 237 / 255, green: 137 / 255, blue: 54 / 255)),
    (L("Amarillo"), Color(red: 214 / 255, green: 175 / 255, blue: 30 / 255)),
    (L("Verde"), Color(red: 56 / 255, green: 161 / 255, blue: 105 / 255)),
    (L("Azul"), Color(red: 49 / 255, green: 130 / 255, blue: 206 / 255)),
    (L("Morado"), Color(red: 139 / 255, green: 92 / 255, blue: 246 / 255)),
]

private func markColor(_ index: UInt32?) -> Color? {
    guard let index, markColors.indices.contains(Int(index)) else { return nil }
    return markColors[Int(index)].color
}

extension Model {
    /// El de la base o, si no tiene, el de su servidor.
    func color(_ id: Int64?) -> Color? {
        guard let id, let mark = colorMarks[id] else { return nil }
        return markColor(mark.database) ?? markColor(mark.server)
    }

    func serverColor(_ ids: [Int64]) -> Color? {
        ids.lazy.compactMap { markColor(self.colorMarks[$0]?.server) }.first
    }

    func loadColors() {
        do {
            colorMarks = Dictionary(uniqueKeysWithValues: try engine.colorMarks().map { ($0.id, $0) })
        } catch { report(error) }
    }

    func setColor(_ ids: [Int64], wholeServer: Bool, _ choice: UInt32?) {
        do {
            try engine.setColor(ids: ids, wholeServer: wholeServer, choice: choice)
        } catch { report(error) }
        loadColors()
    }
}

/// Punto de color delante de un nombre; no ocupa nada si no hay color.
struct MarkDot: View {
    let color: Color?

    var body: some View {
        if let color {
            Circle().fill(color).frame(width: 8, height: 8)
        }
    }
}

struct ColorMenu: View {
    @EnvironmentObject var model: Model
    let ids: [Int64]
    let wholeServer: Bool

    var body: some View {
        Menu("Color") {
            ForEach(markColors.indices, id: \.self) { i in
                Button(markColors[i].name) { model.setColor(ids, wholeServer: wholeServer, UInt32(i)) }
            }
            Button(L("Sin color")) { model.setColor(ids, wholeServer: wholeServer, nil) }
        }
    }
}
