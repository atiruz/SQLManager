import SwiftUI

/// Crear o eliminar una base del servidor de una conexión registrada.
struct DatabaseRequest: Identifiable {
    let id = UUID()
    let profile: Profile
    let dropping: Bool
}

struct DatabaseSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    let request: DatabaseRequest
    @State private var name = ""
    @State private var register = true
    @State private var running = false
    @State private var error = ""

    private var server: String { Model.server(request.profile) }

    private var ready: Bool {
        request.dropping ? name == request.profile.database : !name.trimmingCharacters(in: .whitespaces).isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(request.dropping ? "Eliminar base de datos" : "Crear base de datos").font(.headline)
            if request.dropping {
                Text("Se borrará «\(request.profile.database)» de \(server) con todos sus datos. No se puede deshacer.")
                    .foregroundStyle(.red)
                Text("Escriba el nombre de la base para confirmar:")
            } else {
                Text("Servidor: \(server)")
            }
            TextField("Nombre", text: $name).autocorrectionDisabled()
            if !request.dropping { Toggle("Registrarla y conectar", isOn: $register) }
            if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
            HStack {
                if running { ProgressView().controlSize(.small) }
                Spacer()
                Button("Cancelar") { dismiss() }.keyboardShortcut(.cancelAction).disabled(running)
                Button(request.dropping ? "Eliminar definitivamente" : "Crear") { run() }.disabled(!ready || running)
            }
        }
        .padding()
        .frame(width: 440)
    }

    private func run() {
        running = true
        error = ""
        if request.dropping { drop() } else { create() }
    }

    private func create() {
        let (via, name, register) = (request.profile.id, name.trimmingCharacters(in: .whitespaces), register)
        model.background({ try $0.createDatabase(via: via, name: name, register: register) }) { result in
            running = false
            switch result {
            case let .success(id):
                model.status = "Base de datos «\(name)» creada"
                model.reload()
                if let id { model.connect(id) }
                dismiss()
            case let .failure(failure): error = Model.text(failure)
            }
        }
    }

    private func drop() {
        let profile = request.profile
        // No se puede borrar con conexiones propias abiertas.
        for other in model.profiles
        where other.database == profile.database && Model.server(other) == server && model.connected.contains(other.id) {
            model.disconnect(other.id)
        }
        model.background({ try $0.dropDatabase(id: profile.id) }) { result in
            running = false
            switch result {
            case .success:
                model.status = "Base de datos «\(profile.database)» eliminada"
                model.reload()
                dismiss()
            case let .failure(failure): error = Model.text(failure)
            }
        }
    }
}

/// «Nuevo objeto»: el formulario de tabla o una sentencia de partida.
struct NewObjectItems: View {
    let model: Model
    let conn: Int64

    var body: some View {
        Button("Tabla (formulario)…") { model.newTable(conn) }
        Divider()
        ForEach(newObjectTemplates(), id: \.name) { template in
            Button(template.name) { model.newTab(sql: template.sql, conn: conn) }
        }
    }
}

struct PaletteEntry: Identifiable {
    let id: Int
    let label: String
    let icon: String
    let run: @MainActor () -> Void
}

extension Model {
    /// La base marcada en el árbol o, si no hay, la que se está usando.
    var databaseTarget: Profile? {
        let id = marked ?? toolConnection
        return profiles.first { $0.id == id }
    }

    func paletteEntries() -> [PaletteEntry] {
        var list: [PaletteEntry] = []
        func add(_ label: String, _ icon: String = "command", _ run: @escaping @MainActor () -> Void) {
            list.append(PaletteEntry(id: list.count, label: label, icon: icon, run: run))
        }
        add("Nueva consulta") { self.newTab() }
        add("Registrar base de datos…") { self.editing = .init(profile: newProfile()) }
        add("Registrar un servidor completo…") { self.wizard = .init(profile: newProfile()) }
        add("Usuarios y grupos…") { self.openCurrentUsers() }
        add("Historial") { self.showHistory = true }
        add("Consultas favoritas…") { self.showFavorites = true }
        add("Plantillas de teclado…") { self.showTemplates = true }
        add("Administrar registros…") { self.openManager() }
        add("Contraseñas por servidor…") { self.passwords = .init() }
        if !orphanTabs.isEmpty { add("Traer consultas sin conexión (\(orphanTabs.count))") { self.adoptOrphans() } }
        add("Importar configuración…") { self.chooseImport() }
        add("Exportar configuración…") { self.exportConfig() }
        add("Formatear el SQL") { self.format() }
        add("Plan (EXPLAIN)") { self.launch(.plan) }
        add("Analizar (EXPLAIN ANALYZE)") { self.launch(.analyze) }
        add("Exportar todo…") { self.launch(.export) }
        for theme in [("Tema claro", "claro"), ("Tema oscuro", "oscuro"), ("Tema del sistema", "sistema")] {
            add(theme.0) { UserDefaults.standard.set(theme.1, forKey: "theme") }
        }
        if let profile = databaseTarget {
            add("Crear base de datos… (\(Self.server(profile)))") { self.databaseRequest = .init(profile: profile, dropping: false) }
            add("Eliminar base de datos «\(profile.database)»…") { self.databaseRequest = .init(profile: profile, dropping: true) }
        }
        let conn = toolConnection
        if let conn {
            add("Desconectar la base activa") { self.disconnect(conn) }
            add("Nueva tabla…") { self.newTable(conn) }
            for template in newObjectTemplates() {
                add("Nuevo objeto: \(template.name)") { self.newTab(sql: template.sql, conn: conn) }
            }
            add("Actividad y bloqueos…") { self.openReport(.activity) }
            add("Analizar estadísticas (ANALYZE)…") { self.maintain("ANALYZE") }
            add("Limpiar y analizar (VACUUM)…") { self.maintain("VACUUM (ANALYZE)") }
            add("Respaldar base de datos…") { self.backup() }
            add("Restaurar respaldo…") { self.restore() }
            add("Buscar en la base…") { self.openSearch() }
            add("Comparar bases…") { self.openCompare() }
            add("Ejecutar archivo de script…") { self.openScriptFile() }
            add("Diagrama de la base") { if let conn = self.toolConnection { self.openDiagram(conn, schema: "public") } }
            add("Tamaño de tablas e índices") { self.openReport(.sizes) }
            add("Extensiones") { self.openReport(.extensions) }
            add("Parámetros del servidor") { self.openReport(.settings) }
        }
        for p in profiles {
            add("\(p.name) — \(p.database) en \(Self.server(p))", "cylinder.split.1x2") { self.connect(p.id) }
        }
        if let conn {
            for object in engine.allObjects(id: conn) {
                add("\(object.schema).\(object.name)", "tablecells") { self.describe(conn, object) }
            }
        }
        return list
    }
}

/// Buscador de acciones, bases y objetos (⌘K).
struct PaletteSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    @State private var entries: [PaletteEntry] = []
    @State private var query = ""
    @State private var chosen = 0
    @FocusState private var typing: Bool

    /// Las que contienen todas las palabras; primero las que empiezan por la primera.
    private var found: [PaletteEntry] {
        let words = query.lowercased().split(separator: " ").map(String.init)
        let all = entries.filter { entry in words.allSatisfy { entry.label.lowercased().contains($0) } }
        guard let first = words.first else { return all }
        let starts = { (entry: PaletteEntry) in entry.label.lowercased().hasPrefix(first) }
        return all.filter(starts) + all.filter { !starts($0) }
    }

    var body: some View {
        let shown = found
        VStack(alignment: .leading, spacing: 8) {
            TextField("Acción, base de datos u objeto…", text: $query)
                .focused($typing)
                .autocorrectionDisabled()
                .onSubmit { if shown.indices.contains(chosen) { take(shown[chosen]) } }
                .onKeyPress(.downArrow) { move(1, shown.count) }
                .onKeyPress(.upArrow) { move(-1, shown.count) }
                .onKeyPress(.escape) { dismiss(); return .handled }
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(shown.enumerated()), id: \.element.id) { index, entry in
                            Button { take(entry) } label: {
                                Label(entry.label, systemImage: entry.icon)
                                    .lineLimit(1)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(index == chosen ? Color.accentColor.opacity(0.3) : Color.clear,
                                                in: RoundedRectangle(cornerRadius: 5))
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .id(entry.id)
                        }
                    }
                }
                .onChange(of: chosen) { if found.indices.contains(chosen) { scroll.scrollTo(found[chosen].id) } }
            }
            .frame(height: 300)
            Text(shown.isEmpty ? "Nada coincide." : "\(shown.count) resultados · ↑ ↓ para elegir, Intro para abrir, Esc para cerrar")
                .font(.callout)
                .foregroundStyle(.secondary)
        }
        .padding()
        .frame(width: 540)
        .onAppear { entries = model.paletteEntries(); typing = true }
        .onChange(of: query) { chosen = 0 }
    }

    private func move(_ by: Int, _ count: Int) -> KeyPress.Result {
        if count > 0 { chosen = (chosen + by + count) % count }
        return .handled
    }

    private func take(_ entry: PaletteEntry) {
        dismiss()
        // Con la hoja ya cerrada, la orden puede abrir otra.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { entry.run() }
    }
}
