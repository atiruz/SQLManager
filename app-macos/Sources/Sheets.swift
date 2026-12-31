import SwiftUI
import AppKit

struct ConnectionSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    @State var profile: Profile
    @State private var password = ""
    @State private var sshSecret = ""

    var body: some View {
        VStack(alignment: .leading) {
            Text(L("Registro de la base de datos")).font(.headline)
            Form {
                TextField(L("Nombre del servidor"), text: $profile.hostAlias)
                TextField(L("Servidor"), text: $profile.host)
                TextField(L("Puerto"), value: $profile.port, format: .number.grouping(.never))
                TextField(L("Base de datos"), text: $profile.database)
                TextField(L("Usuario"), text: $profile.user)
                SecureField(L("Contraseña (vacía: se conserva)"), text: $password)
                Picker("SSL", selection: $profile.sslMode) {
                    ForEach(["disable", "prefer", "require", "verify-full"], id: \.self) { Text($0) }
                }
                Toggle(L("Confirmar transacciones manualmente"), isOn: $profile.manualCommit)
                Toggle(L("Mostrar esquemas del sistema"), isOn: $profile.showSystem)
                TunnelFields(profile: $profile, secret: $sshSecret, hint: L("Contraseña o frase de la clave"))
            }
            HStack {
                Spacer()
                Button(L("Cancelar")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(L("Guardar")) { if save() != nil { dismiss() } }
                Button(L("Guardar y conectar")) {
                    if let id = save() {
                        dismiss()
                        model.disconnect(id)
                        model.connect(id)
                    }
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding()
        .frame(width: 480)
    }

    private func save() -> Int64? {
        do {
            let id = try model.engine.saveProfile(profile: profile, password: password, sshSecret: sshSecret)
            model.reload()
            return id
        } catch {
            model.report(error)
            return nil
        }
    }
}

struct ObjectPane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: ObjectWindow

    private var pages: [String] {
        let d = window.description
        return (window.object.kind == .sequence ? [L("Propiedades")] : []) + (d.columns.isEmpty ? [] : [L("Campos")]) + d.sections.map(\.title) + ["DDL"] + (d.dataQuery == nil ? [] : [L("Datos")])
    }

    var body: some View {
        VStack(alignment: .leading) {
            Text(window.title).font(.headline)
            Picker("", selection: $window.page) {
                ForEach(pages, id: \.self) { Text($0).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
            HStack {
                Button(L("Copiar DDL")) {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(window.description.ddl, forType: .string)
                }
                Button(L("Abrir en consulta")) { model.newTab(sql: window.description.ddl) }
                if window.object.kind == .table {
                    Button(L("Modificar…")) { model.designTable(window.conn, window.object) }
                    Button(L("Copiar a…")) { model.openCopy(window.conn, window.object) }
                }
                if window.object.hasRows {
                    Button(L("Exportar…")) {
                        if let query = window.description.exportQuery { model.exportAll(window.conn, query) }
                    }
                    .help(L("Todas las filas"))
                    Button(L("Cargar datos…")) { model.loading = .init(conn: window.conn, object: window.object) }
                    Button(L("Permisos…")) { model.granting = .init(conn: window.conn, object: window.object) }
                }
                Spacer()
                Button(L("Cerrar ventana")) { model.closeWindow(window) }
            }
        }
        .padding()
        .onChange(of: window.page) { loadData() }
        .onChange(of: window.revision) { loadData() }
        .onAppear { loadData(); model.loadSequence(window) }
    }

    @ViewBuilder private var content: some View {
        if window.page == L("Campos") {
            Table(window.description.columns.map(ColumnRow.init)) {
                TableColumn(L("Campo"), value: \.name)
                TableColumn(L("Tipo"), value: \.type)
                TableColumn(L("Clave"), value: \.key)
                TableColumn(L("No nulo"), value: \.notNull)
                TableColumn(L("Por defecto"), value: \.byDefault)
            }
        } else if window.page == L("Propiedades") {
            SequenceForm(window: window)
        } else if window.page == "DDL" && window.object.kind == .function {
            RoutineEditor(window: window)
        } else if window.page == "DDL" {
            SqlEditor(text: .constant(window.description.ddl), editable: false)
        } else if window.page == L("Datos") {
            if let data = window.data {
                ResultView(data: data)
            } else {
                Text(window.dataError.isEmpty ? L("Cargando…") : window.dataError).foregroundStyle(.secondary).textSelection(.enabled)
            }
        } else if let section = window.description.sections.first(where: { $0.title == window.page }) {
            ResultTable(data: GridModel(conn: window.conn, grid: ResultGrid(
                columns: section.columns, rows: section.rows.map { $0.map { Optional($0) } }, count: UInt64(section.rows.count),
                kinds: section.columns.map { _ in .text }, editable: [], readOnly: "", handle: 0)), revision: 0)
                .id(window.page)
        }
    }

    private func loadData() {
        guard window.page == L("Datos"), window.data == nil, let query = window.description.dataQuery else { return }
        let conn = window.conn
        model.background({ try $0.preview(id: conn, statement: query) }) { result in
            switch result {
            case let .success(run):
                if let grid = run.results.first, !run.failed {
                    window.data = GridModel(conn: conn, grid: grid)
                } else {
                    window.dataError = run.messages
                }
            case let .failure(error):
                window.dataError = Model.text(error)
            }
        }
    }
}

struct ColumnRow: Identifiable {
    let column: Column
    init(_ column: Column) { self.column = column }
    var id: String { column.name }
    var name: String { column.name }
    var type: String { column.dataType }
    var key: String { column.primaryKey ? "PK" : (column.unique != nil ? "UQ" : "") }
    var notNull: String { column.notNull ? "✓" : "" }
    var byDefault: String { column.default ?? "" }
}

struct HistorySheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    @State private var search = ""
    @State private var entries: [HistoryEntry] = []

    var body: some View {
        VStack(alignment: .leading) {
            TextField(L("Buscar en el historial"), text: $search)
            List(Array(entries.enumerated()), id: \.offset) { _, entry in
                VStack(alignment: .leading) {
                    Text(L("{} · {} · {} filas · {} ms", entry.at, entry.connection, entry.rows, entry.millis))
                        .font(.caption)
                        .foregroundStyle(entry.error == nil ? Color.secondary : Color.red)
                    Text(entry.sql).lineLimit(3).font(.system(.callout, design: .monospaced))
                }
                .contentShape(Rectangle())
                .onTapGesture(count: 2) { model.openOffline(entry.sql); dismiss() }
            }
            HStack {
                Text(L("Doble clic para abrir en una pestaña")).foregroundStyle(.secondary)
                Spacer()
                Button(L("Cerrar")) { dismiss() }.keyboardShortcut(.cancelAction)
            }
        }
        .padding()
        .frame(width: 700, height: 500)
        .onAppear(perform: load)
        .onChange(of: search) { load() }
    }

    private func load() {
        do { entries = try model.engine.history(search: search) } catch { model.report(error) }
    }
}

/// Sin túnel, SSH o proxy HTTP; los dos últimos comparten servidor y usuario.
struct TunnelFields: View {
    @Binding var profile: Profile
    @Binding var secret: String
    let hint: String

    private var kind: Binding<Int> {
        Binding(
            get: { !profile.sshEnabled ? 0 : profile.httpTunnel ? 2 : 1 },
            set: { new in
                profile.sshEnabled = new != 0
                profile.httpTunnel = new == 2
                // Cada túnel tiene su puerto habitual.
                if new == 1 && profile.sshPort == 8080 { profile.sshPort = 22 }
                if new == 2 && profile.sshPort == 22 { profile.sshPort = 8080 }
            })
    }

    var body: some View {
        Picker(L("Túnel"), selection: kind) {
            Text(L("Sin túnel")).tag(0)
            Text("SSH").tag(1)
            Text(L("Proxy HTTP")).tag(2)
        }
        if profile.sshEnabled && profile.httpTunnel {
            TextField(L("Servidor proxy"), text: $profile.sshHost)
            TextField(L("Puerto del proxy"), value: $profile.sshPort, format: .number.grouping(.never))
            TextField(L("Usuario del proxy"), text: $profile.sshUser)
            SecureField(L("Contraseña del proxy"), text: $secret)
            Text(L("El proxy debe permitir CONNECT. Su contraseña viaja sin cifrar; active SSL para proteger los datos."))
                .font(.caption).foregroundStyle(.secondary)
        } else if profile.sshEnabled {
            TextField(L("Servidor SSH"), text: $profile.sshHost)
            TextField(L("Puerto SSH"), value: $profile.sshPort, format: .number.grouping(.never))
            TextField(L("Usuario SSH"), text: $profile.sshUser)
            Toggle(L("Usar clave privada"), isOn: $profile.sshUseKey)
            TextField(L("Ruta de la clave"), text: $profile.sshKey)
            SecureField(hint, text: $secret)
            Toggle(L("Aceptar servidores SSH nuevos"), isOn: $profile.sshAcceptNew)
        }
    }
}
