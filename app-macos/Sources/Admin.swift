import SwiftUI
import AppKit

/// SQL que se revisa antes de ejecutarlo.
struct ScriptRequest: Identifiable {
    let id = UUID()
    let title: String
    let conn: Int64
    let statements: [String]
    var warning: String?
    /// VACUUM y similares no admiten ir dentro de una transacción.
    var transactional = true
    var done: () -> Void = {}
}

struct ReviewSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    let request: ScriptRequest
    @State private var running = false
    @State private var error = ""

    private var target: String {
        guard let p = model.profiles.first(where: { $0.id == request.conn }) else { return "" }
        return "\(p.database) en \(Model.server(p))"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(request.title).font(.headline)
            Text("Se ejecutará en \(target):")
            ScrollView {
                Text(request.statements.map { redactSql(text: $0) + ";" }.joined(separator: "\n"))
                    .font(.system(.body, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(height: 200)
            if let warning = request.warning { Text(warning).foregroundStyle(.orange) }
            if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
            HStack {
                if running { ProgressView().controlSize(.small) }
                Spacer()
                Button("Cancelar") { dismiss() }.keyboardShortcut(.cancelAction).disabled(running)
                Button("Ejecutar") { run() }.disabled(running)
            }
        }
        .padding()
        .frame(width: 560)
    }

    private func run() {
        running = true
        error = ""
        let (conn, statements) = (request.conn, request.statements)
        let transactional = request.transactional
        model.background({
            if transactional {
                try $0.applyChanges(id: conn, statements: statements)
            } else {
                try $0.runMaintenance(id: conn, statements: statements)
            }
        }) { result in
            running = false
            switch result {
            case .success:
                model.status = "Cambios aplicados"
                request.done()
                dismiss()
            case let .failure(failure):
                error = Model.text(failure)
            }
        }
    }
}

extension Role: Identifiable {
    public var id: UInt32 { oid }
}

private func mark(_ value: Bool) -> some View {
    Image(systemName: value ? "checkmark.square" : "square")
        .foregroundStyle(value ? Color.primary : Color.secondary)
        .frame(maxWidth: .infinity)
}

/// Usuarios y grupos de un servidor.
struct UsersPane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: UsersWindow
    @State private var list = UserList(roles: [], databases: [])
    @State private var selection: UInt32?
    @State private var search = ""
    @State private var loading = false
    @State private var error = ""
    @AppStorage("hideGroups") private var hideGroups = false

    private var conn: Int64? { model.profiles(of: window.server).first { model.connected.contains($0.id) }?.id }

    private var shown: [Role] {
        list.roles.filter { (search.isEmpty || $0.name.localizedCaseInsensitiveContains(search)) && ($0.login || !hideGroups) }
    }

    private var picked: Role? { list.roles.first { $0.oid == selection } }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            toolbar
            if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
            if conn == nil {
                VStack(spacing: 8) {
                    Text("Los usuarios se leen y modifican a través de una base conectada.").foregroundStyle(.secondary)
                    Button("Conectar") { model.connectServer(window.server) }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                table
            }
        }
        .padding(8)
        .onAppear(perform: load)
        .onChange(of: conn) { load() }
        .onChange(of: window.server) { load() }
        .onChange(of: model.usersRevision) { load() }
    }

    private var toolbar: some View {
        HStack {
            Picker("Servidor", selection: Binding(
                get: { window.server },
                set: { window.server = $0; window.title = "Usuarios · \($0)" })) {
                ForEach(model.serverNames, id: \.self) { Text($0).tag($0) }
            }
            .frame(maxWidth: 280)
            Group {
                Button("+ Usuario") { open(nil, login: true) }
                Button("+ Grupo") { open(nil, login: false) }
                Button("Editar") { if let r = picked { open(r, login: r.login) } }.disabled(picked == nil)
                Button("Eliminar") { if let r = picked { remove(r) } }.disabled(picked == nil)
                Button { load() } label: { Image(systemName: "arrow.clockwise") }.help("Volver a leer")
            }
            .disabled(conn == nil || loading)
            Toggle("Ocultar grupos", isOn: $hideGroups)
            TextField("Buscar", text: $search).frame(width: 140)
            if loading { ProgressView().controlSize(.small) }
            Spacer(minLength: 0)
        }
        .controlSize(.small)
    }

    private var table: some View {
        Table(shown, selection: $selection) {
            TableColumn("Nombre") { r in Label(r.name, systemImage: r.login ? "person" : "person.2") }
                .width(min: 120, ideal: 170)
            TableColumn("ID") { r in Text(String(r.oid)) }.width(60)
            TableColumn("Inicia sesión") { r in mark(r.login) }.width(80)
            TableColumn("Superusuario") { r in mark(r.superuser) }.width(80)
            TableColumn("Crea bases") { r in mark(r.createDb) }.width(70)
            TableColumn("Crea roles") { r in mark(r.createRole) }.width(70)
            TableColumn("Hereda") { r in mark(r.inherit) }.width(50)
            TableColumn("Conexiones") { r in Text(String(r.connectionLimit)) }.width(70)
            TableColumn("Válido hasta") { r in Text(r.validUntil.isEmpty ? "Siempre" : r.validUntil) }.width(min: 70, ideal: 100)
            TableColumn("Miembro de") { r in Text(r.memberOf.joined(separator: ", ")) }
        }
        .contextMenu(forSelectionType: UInt32.self) { ids in
            Button("Añadir usuario…") { open(nil, login: true) }
            Button("Añadir grupo…") { open(nil, login: false) }
            if let r = list.roles.first(where: { ids.contains($0.oid) }) {
                Button("Editar o renombrar…") { open(r, login: r.login) }
                Button("Eliminar…") { remove(r) }
                Divider()
                Menu("Pasar sus objetos a") {
                    ForEach(list.roles.filter { $0.oid != r.oid }) { other in
                        Button(other.name) { reassign(r, to: other) }
                    }
                }
            }
            Divider()
            Button("Copiar la lista como CSV") { copyCsv() }
        } primaryAction: { ids in
            if let r = list.roles.first(where: { ids.contains($0.oid) }) { open(r, login: r.login) }
        }
    }

    private func load() {
        guard let conn else { list = UserList(roles: [], databases: []); return }
        loading = true
        model.background({ try $0.users(id: conn) }) { result in
            loading = false
            switch result {
            case let .success(new): list = new; error = ""
            case let .failure(failure): error = Model.text(failure)
            }
        }
    }

    private func open(_ role: Role?, login: Bool) {
        if let conn { model.openRole(conn, role, login: login, in: list) }
    }

    private func remove(_ role: Role) {
        guard let conn else { return }
        model.script = ScriptRequest(
            title: "Eliminar rol", conn: conn, statements: [dropRoleSql(name: role.name)],
            warning: "Se eliminará el rol «\(role.name)». No se puede deshacer.",
            done: { model.usersRevision += 1 })
    }

    private func reassign(_ role: Role, to other: Role) {
        guard let conn else { return }
        let database = model.profiles.first { $0.id == conn }?.database ?? ""
        model.script = ScriptRequest(
            title: "Cambiar propietario de objetos", conn: conn,
            statements: [reassignSql(from: role.name, to: other.name)],
            warning: "Todo lo que «\(role.name)» posee en la base «\(database)» pasará a «\(other.name)». Las demás bases no cambian.",
            done: { model.usersRevision += 1 })
    }

    private func copyCsv() {
        let quote = { (s: String) in "\"" + s.replacingOccurrences(of: "\"", with: "\"\"") + "\"" }
        var lines = ["nombre,id,inicia_sesion,superusuario,crea_bases,crea_roles,hereda,conexiones,valido_hasta,miembro_de"]
        for r in list.roles {
            let cells = [r.name, String(r.oid), String(r.login), String(r.superuser), String(r.createDb), String(r.createRole),
                         String(r.inherit), String(r.connectionLimit), r.validUntil, r.memberOf.joined(separator: ", ")]
            lines.append(cells.map(quote).joined(separator: ","))
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(lines.joined(separator: "\n") + "\n", forType: .string)
    }
}

/// La ficha de un usuario o grupo.
struct RolePane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: RoleWindow

    private func contains(_ list: WritableKeyPath<RoleWindow.Form, [String]>, _ value: String) -> Binding<Bool> {
        Binding(
            get: { window.form[keyPath: list].contains(value) },
            set: { on in
                if on { window.form[keyPath: list].append(value) } else { window.form[keyPath: list].removeAll { $0 == value } }
            })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Button("Revisar y guardar…") { save() }
                    .disabled(window.form.role.name.trimmingCharacters(in: .whitespaces).isEmpty)
                Button(window.dirty ? "Descartar y cerrar" : "Cerrar") { model.discard(window) }
                if window.dirty { Text("Cambios sin guardar").foregroundStyle(.orange) }
            }
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    Form {
                        TextField("Nombre", text: $window.form.role.name)
                        SecureField("Contraseña nueva (vacía: no cambia)", text: $window.form.password)
                        TextField("Límite de conexiones (-1: sin límite)", value: $window.form.role.connectionLimit,
                                  format: .number.grouping(.never))
                        TextField("Válido hasta (AAAA-MM-DD, vacío: siempre)", text: $window.form.role.validUntil)
                    }
                    .frame(maxWidth: 560)
                    Toggle("Puede iniciar sesión", isOn: $window.form.role.login)
                    Toggle("Superusuario", isOn: $window.form.role.superuser)
                    Toggle("Puede crear bases de datos", isOn: $window.form.role.createDb)
                    Toggle("Puede crear roles", isOn: $window.form.role.createRole)
                    Toggle("Hereda los permisos de sus grupos", isOn: $window.form.role.inherit)
                    Divider()
                    HStack(alignment: .top, spacing: 30) {
                        VStack(alignment: .leading) {
                            Text("Miembro de").bold()
                            ForEach(window.groups.filter { $0 != window.form.role.name }, id: \.self) { group in
                                Toggle(group, isOn: contains(\.role.memberOf, group))
                            }
                        }
                        VStack(alignment: .leading) {
                            Text("Acceso a bases del servidor").bold()
                            ForEach(window.databases, id: \.name) { d in
                                Toggle(d.public ? "\(d.name)  (abierta a todos)" : d.name, isOn: contains(\.access, d.name))
                            }
                        }
                    }
                    Text("La casilla concede CONNECT al rol. En las bases abiertas a todos se accede aunque no esté marcada.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .padding()
    }

    private func save() {
        let form = window.form
        let statements = roleChanges(old: window.original, new: form.role, password: form.password,
                                     databases: window.databases, access: form.access)
        if statements.isEmpty { model.status = "No hay cambios"; return }
        var warning: String?
        if let old = window.original, old.name != form.role.name.trimmingCharacters(in: .whitespaces), form.password.isEmpty {
            warning = "Al renombrar, PostgreSQL borra las contraseñas guardadas como MD5."
        } else if form.role.superuser && window.original?.superuser != true {
            warning = "Un superusuario tiene control total del servidor."
        } else if !form.password.isEmpty {
            warning = "La contraseña se envía al servidor dentro del SQL y podría quedar en su log."
        }
        model.script = ScriptRequest(title: "Guardar rol", conn: window.conn, statements: statements, warning: warning) {
            model.discard(window)
            model.usersRevision += 1
        }
    }
}

/// Permisos concedidos directamente sobre una tabla o vista.
struct GrantsSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    let target: ObjectTarget
    @State private var roles: [String] = ["PUBLIC"]
    @State private var current: [Grant] = []
    @State private var role = "PUBLIC"
    @State private var wanted: Set<String> = []
    @State private var error = ""
    @State private var review: ScriptRequest?

    private var direct: Set<String> { Set(current.filter { $0.role == role }.map(\.privilege)) }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Permisos de \(target.object.schema).\(target.object.name)").font(.headline)
            if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
            Picker("Rol", selection: $role) { ForEach(roles, id: \.self) { Text($0).tag($0) } }
            ForEach(privilegeNames(), id: \.self) { privilege in
                Toggle(privilege, isOn: Binding(
                    get: { wanted.contains(privilege) },
                    set: { if $0 { wanted.insert(privilege) } else { wanted.remove(privilege) } }))
            }
            Text("Solo permisos concedidos directamente; no los heredados ni los del propietario.")
                .font(.caption).foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cerrar") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Revisar y aplicar…") { apply() }.disabled(wanted == direct)
            }
        }
        .padding()
        .frame(width: 420)
        .onAppear(perform: load)
        .onChange(of: role) { wanted = direct }
        .sheet(item: $review) { ReviewSheet(request: $0) }
    }

    private func load() {
        let (conn, oid) = (target.conn, target.object.oid)
        model.background({ (try $0.users(id: conn).roles.map(\.name), try $0.tableGrants(id: conn, oid: oid)) }) { result in
            switch result {
            case let .success((names, grants)):
                roles = ["PUBLIC"] + names
                current = grants
                wanted = direct
                error = ""
            case let .failure(failure): error = Model.text(failure)
            }
        }
    }

    private func apply() {
        // En el orden habitual de PostgreSQL.
        let order = privilegeNames()
        let statements = grantChanges(schema: target.object.schema, table: target.object.name, role: role,
                                      before: order.filter(direct.contains), after: order.filter(wanted.contains))
        review = ScriptRequest(title: "Cambiar permisos", conn: target.conn, statements: statements, done: load)
    }
}

/// Carga un CSV o una hoja de cálculo en una tabla.
struct LoadSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    let target: ObjectTarget
    @State private var path = ""
    @State private var sheets: [String] = []
    @State private var sheet = ""
    @State private var delimiter = ","
    @State private var loading = false
    @State private var error = ""

    private var spreadsheet: Bool {
        ["xlsx", "xlsm", "xls", "ods"].contains((path as NSString).pathExtension.lowercased())
    }

    private var destination: String {
        guard let p = model.profiles.first(where: { $0.id == target.conn }) else { return "" }
        return "\(p.database) en \(Model.server(p))"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Cargar datos").font(.headline)
            Text("Destino: \(target.object.schema).\(target.object.name) · \(destination)")
            Text("La primera fila debe nombrar las columnas. Los CSV, en UTF-8. Si una fila falla no se carga ninguna.")
                .font(.caption).foregroundStyle(.secondary)
            HStack {
                Button("Elegir archivo…") { choose() }
                Text(path.isEmpty ? "ninguno" : (path as NSString).lastPathComponent).lineLimit(1).help(path)
            }
            if spreadsheet {
                Picker("Hoja", selection: $sheet) { ForEach(sheets, id: \.self) { Text($0).tag($0) } }
            } else {
                Picker("Separador", selection: $delimiter) {
                    Text("coma").tag(",")
                    Text("punto y coma").tag(";")
                    Text("tabulador").tag("\t")
                    Text("barra").tag("|")
                }
                .pickerStyle(.segmented)
            }
            if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
            HStack {
                if loading { ProgressView().controlSize(.small) }
                Spacer()
                Button("Cancelar") { dismiss() }.keyboardShortcut(.cancelAction).disabled(loading)
                Button("Cargar") { load() }.disabled(path.isEmpty || loading || (spreadsheet && sheet.isEmpty))
            }
        }
        .padding()
        .frame(width: 500)
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.message = "Excel (.xlsx, .xls), OpenDocument (.ods) o CSV"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        path = url.path
        error = ""
        do {
            sheets = try sheetNames(path: path)
        } catch {
            sheets = []
            self.error = Model.text(error)
        }
        sheet = sheets.first ?? ""
    }

    private func load() {
        loading = true
        error = ""
        let (conn, schema, table) = (target.conn, target.object.schema, target.object.name)
        let (file, page, separator) = (path, sheet, delimiter)
        model.background({ try $0.importFile(id: conn, schema: schema, table: table, path: file, sheet: page, delimiter: separator) }) { result in
            loading = false
            switch result {
            case let .success(rows):
                model.status = "Se cargaron \(rows) filas"
                model.dataChanged(target)
                dismiss()
            case let .failure(failure):
                error = Model.text(failure)
            }
        }
    }
}
