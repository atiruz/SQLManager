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
            Text(request.dropping ? L("Eliminar base de datos") : L("Crear base de datos")).font(.headline)
            if request.dropping {
                Text(L("Se borrará «{}» de {} con todos sus datos. No se puede deshacer.", request.profile.database, server))
                    .foregroundStyle(.red)
                Text(L("Escriba el nombre de la base para confirmar:"))
            } else {
                Text(L("Servidor: {}", server))
            }
            TextField(L("Nombre"), text: $name).autocorrectionDisabled()
            if !request.dropping { Toggle(L("Registrarla y conectar"), isOn: $register) }
            if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
            HStack {
                if running { ProgressView().controlSize(.small) }
                Spacer()
                Button(L("Cancelar")) { dismiss() }.keyboardShortcut(.cancelAction).disabled(running)
                Button(request.dropping ? L("Eliminar definitivamente") : L("Crear")) { run() }.disabled(!ready || running)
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
                model.status = L("Base de datos «{}» creada", name)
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
                model.status = L("Base de datos «{}» eliminada", profile.database)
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
        Button(L("Tabla (formulario)…")) { model.newTable(conn) }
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
        add(L("Nueva consulta")) { self.newTab() }
        add(L("Registrar base de datos…")) { self.editing = .init(profile: newProfile()) }
        add(L("Registrar un servidor completo…")) { self.wizard = .init(profile: newProfile()) }
        add(L("Usuarios y grupos…")) { self.openCurrentUsers() }
        add(L("Historial")) { self.showHistory = true }
        add(L("Consultas favoritas…")) { self.showFavorites = true }
        add(L("Plantillas de teclado…")) { self.showTemplates = true }
        add(L("Administrar registros…")) { self.openManager() }
        add(L("Contraseñas por servidor…")) { self.passwords = .init() }
        if !orphanTabs.isEmpty { add(L("Traer consultas sin conexión ({})", orphanTabs.count)) { self.adoptOrphans() } }
        add(L("Importar configuración…")) { self.chooseImport() }
        add(L("Exportar configuración…")) { self.exportConfig() }
        add(L("Formatear el SQL")) { self.format() }
        add("Plan (EXPLAIN)") { self.launch(.plan) }
        add(L("Analizar (EXPLAIN ANALYZE)")) { self.launch(.analyze) }
        add(L("Exportar todo…")) { self.launch(.export) }
        for theme in [(L("Tema claro"), "claro"), (L("Tema oscuro"), "oscuro"), (L("Tema del sistema"), "sistema")] {
            add(theme.0) { UserDefaults.standard.set(theme.1, forKey: "theme") }
        }
        if let profile = databaseTarget {
            add(L("Crear base de datos… ({})", Self.server(profile))) { self.databaseRequest = .init(profile: profile, dropping: false) }
            add(L("Eliminar base de datos «{}»…", profile.database)) { self.databaseRequest = .init(profile: profile, dropping: true) }
        }
        let conn = toolConnection
        if let conn {
            add(L("Desconectar la base activa")) { self.disconnect(conn) }
            add(L("Nueva tabla…")) { self.newTable(conn) }
            for template in newObjectTemplates() {
                add(L("Nuevo objeto: {}", template.name)) { self.newTab(sql: template.sql, conn: conn) }
            }
            add(L("Actividad y bloqueos…")) { self.openReport(.activity) }
            add(L("Analizar estadísticas (ANALYZE)…")) { self.maintain("ANALYZE") }
            add(L("Limpiar y analizar (VACUUM)…")) { self.maintain("VACUUM (ANALYZE)") }
            add(L("Respaldar base de datos…")) { self.backup() }
            add(L("Restaurar respaldo…")) { self.restore() }
            add(L("Buscar en la base…")) { self.openSearch() }
            add(L("Comparar bases…")) { self.openCompare() }
            add(L("Ejecutar archivo de script…")) { self.openScriptFile() }
            add(L("Diagrama de la base")) { if let conn = self.toolConnection { self.openDiagram(conn, schema: "public") } }
            add(L("Tamaño de tablas e índices")) { self.openReport(.sizes) }
            add(L("Extensiones")) { self.openReport(.extensions) }
            add(L("Parámetros del servidor")) { self.openReport(.settings) }
        }
        for p in profiles {
            add(L("{} — {} en {}", p.name, p.database, Self.server(p)), "cylinder.split.1x2") { self.connect(p.id) }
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
            TextField(L("Acción, base de datos u objeto…"), text: $query)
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
            Text(shown.isEmpty ? L("Nada coincide.") : L("{} resultados · ↑ ↓ para elegir, Intro para abrir, Esc para cerrar", shown.count))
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
