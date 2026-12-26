import SwiftUI
import AppKit

struct ViewedCell: Identifiable {
    let id = UUID()
    let column: Int
    let value: String?
}

/// El valor completo de una celda: texto, hexadecimal o imagen.
struct CellSheet: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    let value: String?
    @State private var page = "Texto"

    /// Los bytes del valor: `\x…` de bytea, base64 (suelto o `data:`) o el texto.
    private var bytes: Data {
        guard let value else { return Data() }
        if value.hasPrefix("\\x") {
            let hex = Array(value.utf8.dropFirst(2))
            return Data(stride(from: 0, to: hex.count - 1, by: 2).compactMap {
                UInt8(String(decoding: hex[$0...$0 + 1], as: UTF8.self), radix: 16)
            })
        }
        var text = value
        if text.hasPrefix("data:"), let comma = text.firstIndex(of: ",") {
            text = String(text[text.index(after: comma)...])
        }
        if text.count > 40, let decoded = Data(base64Encoded: text, options: .ignoreUnknownCharacters) { return decoded }
        return Data(value.utf8)
    }

    private var image: NSImage? { NSImage(data: bytes) }

    private var hex: String {
        let data = [UInt8](bytes.prefix(8192))
        return stride(from: 0, to: data.count, by: 16).map { start in
            let line = data[start..<min(start + 16, data.count)]
            let codes = line.map { String(format: "%02X", $0) }.joined(separator: " ")
            let text = String(line.map { (32..<127).contains($0) ? Character(UnicodeScalar($0)) : "." })
            return String(format: "%08X  ", start) + codes.padding(toLength: 48, withPad: " ", startingAt: 0) + " " + text
        }
        .joined(separator: "\n")
    }

    var body: some View {
        VStack(alignment: .leading) {
            Text(title).font(.headline)
            Picker("", selection: $page) {
                ForEach(["Texto", "Hexadecimal"] + (image == nil ? [] : ["Imagen"]), id: \.self) { Text($0).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            ScrollView([.vertical, .horizontal]) {
                if page == "Imagen", let image {
                    Image(nsImage: image)
                } else {
                    Text(page == "Texto" ? String((value ?? "NULL").prefix(20000)) : hex)
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            HStack {
                Button("Copiar") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(value ?? "", forType: .string)
                }
                Spacer()
                Button("Cerrar") { dismiss() }.keyboardShortcut(.cancelAction)
            }
        }
        .padding()
        .frame(width: 720, height: 480)
        .onAppear { if image != nil { page = "Imagen" } }
    }
}
