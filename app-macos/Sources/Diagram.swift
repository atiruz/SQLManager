import SwiftUI

/// Diagrama de un esquema; el núcleo ya entrega las posiciones.
final class DiagramWindow: ToolWindow {
    @Published var schema: String
    @Published var diagram: Diagram?
    @Published var error = ""
    @Published var zoom = 1.0
    override var icon: String { "point.3.connected.trianglepath.dotted" }

    init(conn: Int64, schema: String, title: String) {
        self.schema = schema
        super.init(conn: conn, title: title)
    }
}

extension Model {
    func openDiagram(_ conn: Int64, schema: String) {
        let open = windows.lazy.compactMap { $0 as? DiagramWindow }.first { $0.conn == conn }
        let window = open ?? DiagramWindow(conn: conn, schema: schema, title: L("Diagrama"))
        if open == nil { windows.append(window) }
        activeWindow = window.id
        loadDiagram(window, schema: schema)
    }

    func loadDiagram(_ window: DiagramWindow, schema: String) {
        let conn = window.conn
        let database = profiles.first { $0.id == conn }?.database ?? ""
        window.title = L("Diagrama · {} · {}", database, schema)
        (window.schema, window.diagram, window.error) = (schema, nil, "")
        background({ try $0.diagram(id: conn, schema: schema) }) { result in
            // Se descarta si entretanto se eligió otro esquema.
            guard window.schema == schema else { return }
            switch result {
            case let .success(diagram): window.diagram = diagram
            case let .failure(error): window.error = error.localizedDescription
            }
        }
    }
}

struct DiagramPane: View {
    @EnvironmentObject private var model: Model
    @ObservedObject var window: DiagramWindow

    private var schemas: [String] {
        let known = model.visibleSchemas(window.conn)
        return known.contains(window.schema) ? known : known + [window.schema]
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Picker(L("Esquema"), selection: Binding(
                    get: { window.schema },
                    set: { model.loadDiagram(window, schema: $0) })) {
                    ForEach(schemas, id: \.self) { Text($0) }
                }
                .frame(maxWidth: 260)
                Button(L("Actualizar")) { model.loadDiagram(window, schema: window.schema) }
                Divider().frame(height: 16)
                Button("−") { window.zoom = max(0.3, window.zoom - 0.1) }.help(L("Alejar"))
                Button("\(Int((window.zoom * 100).rounded())) %") { window.zoom = 1 }.help(L("Tamaño real"))
                Button("+") { window.zoom = min(2, window.zoom + 0.1) }.help(L("Acercar"))
                if let d = window.diagram {
                    Text(L("{} tablas · {} relaciones · doble clic abre una tabla", d.tables.count, d.links.count))
                        .foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer()
            }
            .padding(8)
            Divider()
            if !window.error.isEmpty {
                Text(window.error).foregroundStyle(.red).textSelection(.enabled)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let d = window.diagram {
                if d.tables.isEmpty {
                    Text(L("Este esquema no tiene tablas.")).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ScrollView([.horizontal, .vertical]) { canvas(d) }
                        .defaultScrollAnchor(.topLeading)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    private func canvas(_ d: Diagram) -> some View {
        let zoom = window.zoom
        return Canvas { context, _ in
            context.scaleBy(x: zoom, y: zoom)
            for l in d.links {
                var path = Path()
                path.move(to: CGPoint(x: l.x1, y: l.y1))
                path.addCurve(to: CGPoint(x: l.x2, y: l.y2),
                              control1: CGPoint(x: l.cx1, y: l.cy1), control2: CGPoint(x: l.cx2, y: l.cy2))
                context.stroke(path, with: .color(.secondary), lineWidth: 1.5)
                // Punto en el extremo referenciado.
                context.fill(Path(ellipseIn: CGRect(x: l.x2 - 3.5, y: l.y2 - 3.5, width: 7, height: 7)),
                             with: .color(.secondary))
            }
            for t in d.tables { draw(t, in: context) }
        }
        .frame(width: d.width * zoom, height: d.height * zoom)
        .contentShape(Rectangle())
        .gesture(SpatialTapGesture(count: 2).onEnded { tap in
            let point = CGPoint(x: tap.location.x / zoom, y: tap.location.y / zoom)
            guard let t = d.tables.first(where: {
                CGRect(x: $0.x, y: $0.y, width: $0.width, height: $0.height).contains(point)
            }) else { return }
            model.describe(window.conn, Object(schema: t.schema, name: t.name, kind: .table, oid: t.oid, flavor: .value))
        })
    }

    private func draw(_ t: DiagramTable, in context: GraphicsContext) {
        // Medidas de `core::diagram`.
        let (header, row) = (26.0, 18.0)
        let rect = CGRect(x: t.x, y: t.y, width: t.width, height: t.height)
        let shape = Path(roundedRect: rect, cornerRadius: 6)
        context.fill(shape, with: .color(Color(nsColor: .textBackgroundColor)))
        var inside = context
        inside.clip(to: shape)
        inside.fill(Path(CGRect(x: t.x, y: t.y, width: t.width, height: header)), with: .color(.accentColor))
        inside.draw(Text(t.title).font(.system(size: 13, weight: .semibold)).foregroundStyle(.white),
                    at: CGPoint(x: rect.midX, y: t.y + header / 2))
        for (i, c) in t.columns.enumerated() {
            let y = t.y + header + row * (Double(i) + 0.5) + 2
            let color: Color = c.primary ? .accentColor : c.foreign ? .orange : .primary
            if c.primary || c.foreign {
                inside.draw(Text(c.primary ? "PK" : "FK").font(.system(size: 9, weight: .bold)).foregroundStyle(color),
                            at: CGPoint(x: t.x + 8, y: y), anchor: .leading)
            }
            inside.draw(Text(c.name).font(.system(size: 12)).foregroundStyle(.primary),
                        at: CGPoint(x: t.x + 28, y: y), anchor: .leading)
            inside.draw(Text(c.kind).font(.system(size: 11)).foregroundStyle(.secondary),
                        at: CGPoint(x: rect.maxX - 8, y: y), anchor: .trailing)
        }
        context.stroke(shape, with: .color(.secondary), lineWidth: 1)
    }
}
