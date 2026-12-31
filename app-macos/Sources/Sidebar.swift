import SwiftUI

/// Árbol de servidores, bases, esquemas y objetos.
struct Sidebar: View {
    @EnvironmentObject var model: Model
    @State private var removing: Profile?

    private var servers: [(name: String, list: [Profile])] {
        let shown = model.profiles.filter { model.matches($0) }
        let groups = Dictionary(grouping: shown, by: Model.server)
        return groups.keys.sorted().map { ($0, groups[$0]!.sorted { $0.name < $1.name }) }
    }

    var body: some View {
        ScrollViewReader { proxy in
            tree.onChange(of: model.revealed) {
                guard let id = model.revealed, let p = model.profiles.first(where: { $0.id == id }) else { return }
                // Primero el servidor: el árbol no crea las filas que están fuera
                // de la vista y no puede ir directo a la base.
                proxy.scrollTo(Model.server(p), anchor: .top)
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { proxy.scrollTo("db:\(id)", anchor: .center) }
            }
        }
    }

    private var tree: some View {
        List {
            ForEach(servers, id: \.name) { server in
                DisclosureGroup(isExpanded: model.isOpen("s:\(server.name)")) {
                    ForEach(server.list, id: \.id) { profile in
                        DatabaseNode(profile: profile, removing: $removing)
                    }
                } label: {
                    HStack(spacing: 5) {
                        MarkDot(color: model.serverColor(server.list.map(\.id)))
                        Label(server.name, systemImage: "server.rack")
                    }
                        .lineLimit(1)
                        .help(server.name)
                        .contextMenu {
                            ColorMenu(ids: server.list.map(\.id), wholeServer: true)
                            Button(L("Administrar registros…")) { model.openManager(server.list.first?.id) }
                            Button(L("Contraseñas…")) { model.passwords = .init(only: server.list.map(\.id)) }
                            Button(L("Usuarios y grupos…")) {
                                if let p = server.list.first { model.openUsers(Model.server(p)) }
                            }
                            Button(L("Registrar más bases de este servidor…")) {
                                if let p = server.list.first { model.wizard = .init(profile: p) }
                            }
                        }
                }
            }
            if model.profiles.isEmpty {
                Text(L("Registre una base de datos con el botón +")).foregroundStyle(.secondary)
            }
        }
        .searchable(text: $model.filter, placement: .sidebar, prompt: L("Buscar base u objeto"))
        .confirmationDialog(L("¿Eliminar el registro «{}»?", removing?.name ?? ""), isPresented: Binding(
            get: { removing != nil }, set: { if !$0 { removing = nil } })) {
            Button(L("Eliminar registro"), role: .destructive) {
                if let p = removing {
                    model.disconnect(p.id)
                    do { try model.engine.deleteProfile(id: p.id) } catch { model.report(error) }
                    model.reload()
                }
                removing = nil
            }
        }
    }
}

extension Model {
    /// Con filtro todo se muestra abierto; sin él, como lo dejó el usuario.
    func isOpen(_ key: String) -> Binding<Bool> {
        Binding(
            get: { !self.filter.isEmpty || self.expanded.contains(key) },
            set: { open in if open { self.expanded.insert(key) } else { self.expanded.remove(key) } })
    }

    func hit(_ text: String) -> Bool { filter.isEmpty || text.localizedCaseInsensitiveContains(filter) }

    /// Una base se ve si coincide ella o alguno de sus objetos cargados.
    func matches(_ p: Profile) -> Bool {
        hit(p.name) || hit(p.database)
            || objects.contains { $0.key.hasPrefix("\(p.id)/") && $0.value.contains { hit($0.name) } }
    }
}

struct DatabaseNode: View {
    @EnvironmentObject var model: Model
    let profile: Profile
    @Binding var removing: Profile?

    var body: some View {
        if model.connected.contains(profile.id) {
            DisclosureGroup(isExpanded: model.isOpen("d:\(profile.id)")) {
                ForEach(model.visibleSchemas(profile.id), id: \.self) { schema in
                    SchemaNode(conn: profile.id, schema: schema)
                }
            } label: { label }
        } else {
            label
        }
    }

    /// El servidor ya es el nodo superior; el usuario solo si hace falta.
    private var title: String {
        let repeated = model.profiles.contains {
            $0.id != profile.id && $0.database == profile.database && Model.server($0) == Model.server(profile)
        }
        return repeated ? "\(profile.database) · \(profile.user)" : profile.database
    }

    private var label: some View {
        Label {
            HStack(spacing: 5) {
                MarkDot(color: model.color(profile.id))
                Text(title).lineLimit(1)
            }
        } icon: {
            Image(systemName: model.connected.contains(profile.id) ? "cylinder.split.1x2.fill" : "cylinder.split.1x2")
                .foregroundStyle(model.connected.contains(profile.id) ? Color.green : Color.secondary)
        }
        .help(profile.name)
        .id("db:\(profile.id)")
        .padding(.horizontal, 4)
        .background(model.marked == profile.id ? Color.accentColor.opacity(0.25) : Color.clear, in: RoundedRectangle(cornerRadius: 5))
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { model.connect(profile.id) }
        .onTapGesture { model.marked = profile.id }
        .contextMenu {
            if model.connected.contains(profile.id) {
                Button(L("Abrir ventana de consultas")) { model.reopenQueries(profile.id) }
                Menu(L("Nuevo objeto")) { NewObjectItems(model: model, conn: profile.id) }
                Button(L("Desconectar")) { model.disconnect(profile.id) }
            } else {
                Button(L("Conectar")) { model.connect(profile.id) }
            }
            Button(L("Usuarios y grupos…")) { model.openUsers(Model.server(profile)) }
            ColorMenu(ids: [profile.id], wholeServer: false)
            Button(L("Crear base de datos…")) { model.databaseRequest = .init(profile: profile, dropping: false) }
            Button(L("Eliminar base de datos…"), role: .destructive) {
                model.databaseRequest = .init(profile: profile, dropping: true)
            }
            Button(L("Editar registro…")) { model.editing = .init(profile: profile) }
            Button(L("Registrar más bases de este servidor…")) { model.wizard = .init(profile: profile) }
            Button(L("Eliminar registro…"), role: .destructive) { removing = profile }
        }
    }
}

struct SchemaNode: View {
    @EnvironmentObject var model: Model
    let conn: Int64
    let schema: String

    private var key: String { "c:\(conn)/\(schema)" }
    private var list: [Object] { model.objects["\(conn)/\(schema)"] ?? [] }

    var body: some View {
        // Al filtrar, los esquemas sin coincidencias se ocultan.
        if model.filter.isEmpty || list.contains(where: { model.hit($0.name) }) {
            DisclosureGroup(isExpanded: model.isOpen(key)) {
                ForEach(ObjectStyle.all, id: \.title) { style in
                    let items = list.filter { $0.kind == style.kind && model.hit($0.name) }
                    if !items.isEmpty {
                        DisclosureGroup(isExpanded: model.isOpen("g:\(conn)/\(schema)/\(style.title)")) {
                            ForEach(items, id: \.oid) { object in
                                Label {
                                    Text(object.name)
                                } icon: {
                                    ObjectIcon(object: object, style: style)
                                }
                                .lineLimit(1)
                                .help(object.name)
                                .contentShape(Rectangle())
                                .onTapGesture(count: 2) { model.describe(conn, object) }
                                .contextMenu {
                                    Button(L("Abrir")) { model.describe(conn, object) }
                                    if object.kind == .table {
                                        Button(L("Modificar tabla…")) { model.designTable(conn, object) }
                                        Button(L("Copiar a otra conexión…")) { model.openCopy(conn, object) }
                                    }
                                    if object.hasRows {
                                        Button(L("Cargar datos…")) { model.loading = .init(conn: conn, object: object) }
                                        Button(L("Permisos…")) { model.granting = .init(conn: conn, object: object) }
                                    }
                                }
                            }
                        } label: {
                            Label {
                                Text("\(style.title) (\(items.count))")
                            } icon: {
                                Image(systemName: style.icon).foregroundStyle(style.color)
                            }
                            .contextMenu {
                                if style.kind == .table {
                                    Button(L("Nueva tabla…")) { model.newTable(conn, schema: schema) }
                                }
                            }
                        }
                    }
                }
            } label: {
                Label {
                    Text(schema)
                } icon: {
                    Image(systemName: "folder.fill").foregroundStyle(.yellow)
                }
                .contextMenu {
                    Button(L("Nueva tabla…")) { model.newTable(conn, schema: schema) }
                    Button(L("Diagrama del esquema")) { model.openDiagram(conn, schema: schema) }
                }
            }
            .onAppear { if model.isOpen(key).wrappedValue { model.loadObjects(conn, schema) } }
            .onChange(of: model.expanded) { if model.expanded.contains(key) { model.loadObjects(conn, schema) } }
        }
    }
}

extension Object {
    /// Tablas y vistas: admiten carga de datos y permisos.
    var hasRows: Bool { [.table, .view, .materializedView, .foreignTable].contains(kind) }
}

/// Las funciones distinguen valor, conjunto (SETOF) y procedimiento.
struct ObjectIcon: View {
    let object: Object
    let style: ObjectStyle

    var body: some View {
        if object.kind == .function {
            switch object.flavor {
            case .set:
                Image(systemName: "square.stack.3d.up.fill").foregroundStyle(.purple).help(L("Devuelve un conjunto (SETOF / TABLE)"))
            case .procedure:
                Image(systemName: "p.square.fill").foregroundStyle(.teal).help(L("Procedimiento"))
            case .value:
                Image(systemName: "f.circle.fill").foregroundStyle(.orange).help(L("Devuelve un valor"))
            }
        } else {
            Image(systemName: style.icon).foregroundStyle(style.color)
        }
    }
}

struct ObjectStyle {
    let kind: ObjectKind
    let title: String
    let icon: String
    let color: Color

    static let all: [ObjectStyle] = [
        .init(kind: .table, title: L("Tablas"), icon: "tablecells.fill", color: .blue),
        .init(kind: .view, title: L("Vistas"), icon: "eye", color: .teal),
        .init(kind: .materializedView, title: L("Vistas materializadas"), icon: "eye.fill", color: .teal),
        .init(kind: .foreignTable, title: L("Tablas foráneas"), icon: "tablecells.badge.ellipsis", color: .indigo),
        .init(kind: .sequence, title: L("Secuencias"), icon: "number.square.fill", color: .green),
        .init(kind: .function, title: L("Funciones"), icon: "function", color: .orange),
        .init(kind: .type, title: L("Tipos"), icon: "t.square.fill", color: .gray),
        .init(kind: .index, title: L("Índices"), icon: "list.number", color: .yellow),
        .init(kind: .trigger, title: "Triggers", icon: "bolt.fill", color: .red),
    ]
}
