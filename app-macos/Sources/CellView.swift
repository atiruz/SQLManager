import SwiftUI
import AppKit
import UniformTypeIdentifiers

struct ViewedCell: Identifiable {
    let id = UUID()
    let column: Int
    let value: String?
}

/// El último XSD elegido, para no buscarlo en cada celda.
@MainActor private var lastSchema: URL?

/// El valor completo de una celda: texto, XML, hexadecimal o imagen.
struct CellSheet: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    let value: String?
    @State private var page = L("Texto")
    /// El valor sangrado y en colores, si es XML.
    @State private var xml: AttributedString?
    @State private var check: XmlCheck?
    @State private var schema = lastSchema

    /// El texto del valor; un `bytea` se mira por sus bytes.
    private static func decoded(_ value: String?, bytes: Data) -> String? {
        guard let value else { return nil }
        return value.hasPrefix("\\x") ? String(data: bytes, encoding: .utf8) : value
    }

    private func validate(_ xsd: URL?) {
        guard let text = Self.decoded(value, bytes: bytes) else { return }
        check = checkXml(text: text, xsd: xsd?.path)
    }

    private func chooseSchema() {
        let panel = NSOpenPanel()
        panel.message = L("Esquema XSD con el que validar")
        panel.allowedContentTypes = UTType(filenameExtension: "xsd").map { [$0, .xml] } ?? []
        guard panel.runModal() == .OK, let url = panel.url else { return }
        schema = url
        lastSchema = url
        validate(url)
    }

    @ViewBuilder private var validation: some View {
        HStack {
            Button(L("Comprobar formato")) { validate(nil) }
            Button(L("Validar con XSD…")) { chooseSchema() }
            if let schema {
                Button(L("Validar con «{}»", schema.lastPathComponent)) { validate(schema) }
                    .help(schema.path)
            }
        }
        if let check {
            let message = Text(check.message)
                .foregroundStyle(check.valid ? Color.green : Color.red)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            // Se ve entero; solo una lista larga de errores lleva desplazamiento,
            // para no dejar fuera el XML y el botón de cerrar.
            let rows = check.message.split(separator: "\n").reduce(0) { $0 + 1 + $1.count / 90 }
            if rows <= 10 {
                message
            } else {
                ScrollView { message }.frame(height: 180)
            }
        }
    }

    private static func colored(_ value: String?, bytes: Data) -> AttributedString? {
        guard let text = decoded(value, bytes: bytes),
              let view = xmlView(text: text) else { return nil }
        let all = view.text as NSString
        let limit = min(all.length, 20000)
        var out = AttributedString()
        var done = 0
        func add(_ end: Int, _ color: NSColor) {
            guard end > done else { return }
            var piece = AttributedString(all.substring(with: NSRange(location: done, length: end - done)))
            piece.foregroundColor = Color(nsColor: color)
            out.append(piece)
            done = end
        }
        for span in view.spans where Int(span.start) < limit {
            add(Int(span.start), .textColor)
            add(min(Int(span.start + span.length), limit), span.color.nsColor)
        }
        add(limit, .textColor)
        return out
    }

    /// Los bytes del valor: `\x…` de bytea, base64 (suelto o `data:`) o el texto.
    private var bytes: Data {
        guard let value else { return Data() }
        if value.hasPrefix("\\x") {
            let hex = Array(value.utf8.dropFirst(2))
            return Data(stride(from: 0, to: hex.count - 1, by: 2).compactMap {
                UInt8(String(decoding: hex[$0...$0 + 1], as: UTF8.self), radix: 16)
            })
        }
        // Un XML largo podría pasar por base64.
        if value.drop(while: \.isWhitespace).hasPrefix("<") { return Data(value.utf8) }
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
                ForEach([L("Texto")] + (xml == nil ? [] : ["XML"]) + ["Hexadecimal"] + (image == nil ? [] : [L("Imagen")]), id: \.self) { Text($0).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            if page == "XML" { validation }
            GeometryReader { area in
            ScrollView([.vertical, .horizontal]) {
                Group {
                if page == L("Imagen"), let image {
                    Image(nsImage: image)
                } else if page == "XML", let xml {
                    Text(xml)
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)
                } else {
                    Text(page == L("Texto") ? String((value ?? "NULL").prefix(20000)) : hex)
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)
                }
                }
                .frame(minWidth: area.size.width, minHeight: area.size.height, alignment: .topLeading)
            }
            }
            HStack {
                Button(L("Copiar")) {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(value ?? "", forType: .string)
                }
                Spacer()
                Button(L("Cerrar")) { dismiss() }.keyboardShortcut(.cancelAction)
            }
        }
        .padding()
        .frame(width: 720, height: 480)
        .onAppear {
            xml = Self.colored(value, bytes: bytes)
            if image != nil { page = L("Imagen") } else if xml != nil { page = "XML" }
        }
    }
}
