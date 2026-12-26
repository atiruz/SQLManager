import SwiftUI
import AppKit

/// Pantalla de bienvenida, mientras no hay ninguna conexión abierta.
struct WelcomeView: View {
    @EnvironmentObject var model: Model
    @State private var recent: [Profile] = []

    private let shortcuts = [
        ("Doble clic", "Conectar la base marcada en el árbol"),
        ("F9  ·  ⌘↩", "Ejecutar la consulta o solo lo seleccionado"),
        ("⌘N", "Nueva consulta"),
        ("Ctrl+Espacio", "Listar los objetos de la base"),
        ("⇧⌘F", "Formatear el SQL"),
        ("⌘F", "Buscar y reemplazar"),
        ("⌘Y", "Historial"),
    ]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                VStack(spacing: 6) {
                    Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 96, height: 96)
                    Text("SQLManager").font(.system(size: 30, weight: .semibold))
                    Text("Consultas, datos y análisis para PostgreSQL")
                    Text("Versión 1.0 · rev. \(revision()) · servidores PostgreSQL 10 o posteriores").foregroundStyle(.secondary).font(.callout)
                }
                .frame(maxWidth: .infinity)
                HStack {
                    Button { model.editing = .init(profile: newProfile()) } label: { Label("Registrar base o servidor", systemImage: "plus") }
                        .buttonStyle(.borderedProminent)
                    Button { model.showHistory = true } label: { Label("Historial", systemImage: "clock") }
                }
                .frame(maxWidth: .infinity)
                VStack(alignment: .leading, spacing: 8) {
                    Text("Últimas conexiones").font(.headline)
                    if recent.isEmpty {
                        Text(model.profiles.isEmpty
                             ? "Todavía no hay conexiones. Registre una base o un servidor para empezar."
                             : "Aún no se ha conectado a ninguna base. Elija una en el árbol con doble clic.")
                            .foregroundStyle(.secondary)
                    }
                    ForEach(recent, id: \.id) { p in
                        HStack {
                            Image(systemName: "cylinder.split.1x2.fill").foregroundStyle(.blue)
                            MarkDot(color: model.color(p.id))
                            Text(p.name).lineLimit(1)
                            Text(p.user)
                                .foregroundStyle(.secondary).lineLimit(1)
                            Spacer()
                            Button { model.connect(p.id) } label: { Label("Conectar", systemImage: "play.fill") }
                        }
                    }
                }
                VStack(alignment: .leading, spacing: 8) {
                    Text("Para sacarle partido").font(.headline)
                    Grid(alignment: .leading, horizontalSpacing: 18, verticalSpacing: 5) {
                        ForEach(shortcuts, id: \.0) { keys, what in
                            GridRow {
                                Text(keys).font(.system(.callout, design: .monospaced))
                                Text(what)
                            }
                        }
                    }
                }
                Text("Las contraseñas se guardan en el llavero del sistema; las conexiones y el historial, en este equipo.")
                    .font(.callout).foregroundStyle(.secondary)
            }
            .padding(28)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
        }
        .onAppear(perform: load)
        .onChange(of: model.profiles) { load() }
    }

    private func load() {
        let ids = (try? model.engine.recent()) ?? []
        recent = ids.compactMap { id in model.profiles.first { $0.id == id } }
    }
}
