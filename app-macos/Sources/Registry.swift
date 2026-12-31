import SwiftUI

/// Administrador de registros: qué bases de cada servidor están registradas,
/// y edición o baja de un servidor completo.
final class ManagerWindow: InternalWindow {
    /// Una de las conexiones del servidor elegido; lo identifica.
    @Published var member: Int64
    @Published var rows: [RegistryRow] = []
    /// Bases que hay en el servidor; vacío si aún no se sabe.
    @Published var available: [String]?
    @Published var loading = false
    @Published var message = ""
    /// Distingue consultas, para descartar respuestas antiguas.
    var request = 0
    override var icon: String { "list.bullet.rectangle" }

    init(member: Int64) {
        self.member = member
        super.init(title: L("Administrador de registros"))
    }
}

/// Las conexiones a las que se les pide contraseña; vacío son todas.
struct PasswordRequest: Identifiable {
    let id = UUID()
    var only: [Int64]?
}

extension Model {
    func openManager(_ member: Int64? = nil) {
        guard let member = member ?? marked ?? profiles.first?.id else {
            status = L("Todavía no hay ninguna conexión registrada")
            return
        }
        if let open = windows.first(where: { $0 is ManagerWindow }) as? ManagerWindow {
            activeWindow = open.id
            if !group(of: open.member).contains(where: { $0.id == member }) { choose(open, member) }
            return
        }
        let window = ManagerWindow(member: member)
        windows.append(window)
        activeWindow = window.id
        choose(window, member)
    }

    /// Las conexiones del servidor al que pertenece `member`.
    func group(of member: Int64) -> [Profile] {
        let groups = (try? engine.serverGroups()) ?? []
        let ids = groups.first { $0.ids.contains(member) }?.ids ?? []
        return profiles.filter { ids.contains($0.id) }
    }

    /// El registro que presta los datos de acceso: uno conectado, si lo hay.
    func reference(_ list: [Profile]) -> Profile? {
        list.first { connected.contains($0.id) } ?? list.first
    }

    func choose(_ window: ManagerWindow, _ member: Int64) {
        window.member = member
        window.available = nil
        rebuild(window)
        readServer(window)
    }

    /// Una fila por registro y otra por cada base sin registrar.
    func rebuild(_ window: ManagerWindow) {
        let list = group(of: window.member)
        var rows = list.map { RegistryRow(id: $0.id, database: $0.database, checked: true) }
        if !list.isEmpty {
            for database in window.available ?? [] where !list.contains(where: { $0.database == database }) {
                rows.append(RegistryRow(id: nil, database: database, checked: false))
            }
        }
        window.rows = rows.sorted { $0.database.lowercased() < $1.database.lowercased() }
    }

    func readServer(_ window: ManagerWindow) {
        guard let profile = reference(group(of: window.member)) else { return }
        window.request += 1
        let request = window.request
        window.loading = true
        window.message = ""
        background({ try $0.serverDatabases(profile: profile, password: "", sshSecret: "") }) { result in
            guard window.request == request else { return }
            window.loading = false
            switch result {
            case let .success(databases): window.available = databases
            case let .failure(error): window.message = L("No se pudo leer el servidor: {}", Self.text(error))
            }
            self.rebuild(window)
        }
    }

    private func forget(_ ids: [Int64]) {
        for id in ids where connected.contains(id) { disconnect(id) }
    }

    func applyRegistrations(_ window: ManagerWindow) {
        let list = group(of: window.member)
        guard let template = reference(list) else { return }
        let rows = window.rows
        let removed = rows.compactMap { $0.checked ? nil : $0.id }
        let survivors = rows.compactMap { $0.checked ? $0.id : nil }
        forget(removed)
        do {
            let done = try engine.applyRegistrations(template: template.id, rows: rows)
            status = L("Registradas: {} · quitadas: {}", done.added, done.removed)
        } catch { report(error) }
        reload()
        // Si se quitaron todas las anteriores, queda alguna alta o ninguna.
        let added = rows.filter { $0.id == nil && $0.checked }.map(\.database)
        let next = survivors.first ?? profiles.first { p in
            added.contains(p.database) && p.host == template.host && p.port == template.port
        }?.id
        if let next {
            window.member = next
            rebuild(window)
        } else {
            closeWindow(window)
        }
    }

    func removeServer(_ window: ManagerWindow) {
        let ids = group(of: window.member).map(\.id)
        forget(ids)
        do {
            for id in ids { try engine.deleteProfile(id: id) }
            status = L("Servidor quitado de la lista")
            closeWindow(window)
        } catch { report(error) }
        reload()
    }
}

struct ManagerPane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: ManagerWindow
    @State private var editing = false
    @State private var confirmingApply = false
    @State private var confirmingRemove = false

    private var groups: [ServerGroup] { (try? model.engine.serverGroups()) ?? [] }
    private var removed: [String] { window.rows.filter { $0.id != nil && !$0.checked }.map(\.database) }
    private var added: Int { window.rows.filter { $0.id == nil && $0.checked }.count }

    /// El registro existe pero el servidor ya no tiene esa base.
    private func missing(_ database: String) -> Bool {
        window.available.map { !$0.contains(database) } ?? false
    }

    var body: some View {
        let list = model.group(of: window.member)
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(window.title).font(.headline)
                if window.loading { ProgressView().controlSize(.small) }
                Spacer()
                Button(L("Cerrar ventana")) { model.closeWindow(window) }
            }
            Picker(L("Servidor"), selection: Binding(
                get: { groups.first { $0.ids.contains(window.member) }?.ids.first ?? window.member },
                set: { model.choose(window, $0) })) {
                ForEach(groups, id: \.ids) { Text($0.heading).tag($0.ids.first ?? 0) }
            }
            .frame(maxWidth: 520)
            HStack {
                Button(L("Actualizar lista")) { model.readServer(window) }.disabled(window.loading)
                Button(L("Editar servidor…")) { editing = true }.disabled(list.isEmpty)
                Button(L("Quitar servidor…"), role: .destructive) { confirmingRemove = true }.disabled(list.isEmpty)
            }
            if !window.message.isEmpty { Text(window.message).foregroundStyle(.orange).textSelection(.enabled) }
            HStack {
                Button(L("Marcar todas")) {
                    for i in window.rows.indices where !missing(window.rows[i].database) { window.rows[i].checked = true }
                }
                Button(L("Desmarcar todas")) {
                    for i in window.rows.indices { window.rows[i].checked = false }
                }
                Button(L("Desmarcar inexistentes")) {
                    for i in window.rows.indices where missing(window.rows[i].database) { window.rows[i].checked = false }
                }
                .disabled(!window.rows.contains { missing($0.database) })
            }
            List {
                ForEach(window.rows.indices, id: \.self) { i in row(i) }
            }
            HStack {
                Button(L("Aplicar cambios")) {
                    if removed.isEmpty { model.applyRegistrations(window) } else { confirmingApply = true }
                }
                Text(L("Altas: {} · bajas: {}", added, removed.count)).foregroundStyle(.secondary)
            }
        }
        .padding()
        .confirmationDialog(removed.count == 1 ? L("¿Quitar de la lista 1 registro?") : L("¿Quitar de la lista {} registros?", removed.count), isPresented: $confirmingApply) {
            Button(L("Confirmar cambios"), role: .destructive) { model.applyRegistrations(window) }
        } message: {
            Text(L("{}\nTambién se olvidan sus contraseñas guardadas. Las bases no se borran del servidor.", removed.joined(separator: ", ")))
        }
        .confirmationDialog(L("¿Quitar el servidor y sus {} registros?", list.count), isPresented: $confirmingRemove) {
            Button(L("Quitar {} registros", list.count), role: .destructive) { model.removeServer(window) }
        } message: {
            Text(L("También se olvidan sus contraseñas guardadas. Las bases no se borran del servidor."))
        }
        .sheet(isPresented: $editing) {
            if let template = model.reference(list) {
                ServerSheet(window: window, ids: list.map(\.id), before: template)
            }
        }
    }

    private func row(_ i: Int) -> some View {
        // Al rehacer la lista, la vista anterior aún puede leer un índice que ya no existe.
        let checked = Binding(
            get: { window.rows.indices.contains(i) && window.rows[i].checked },
            set: { if window.rows.indices.contains(i) { window.rows[i].checked = $0 } })
        let database = window.rows.indices.contains(i) ? window.rows[i].database : ""
        return HStack(spacing: 10) {
            Toggle("", isOn: checked).labelsHidden().help(L("Registrar"))
            Text(missing(database) ? L("{} (ya no existe)", database) : database)
                .foregroundStyle(missing(database) ? Color.red : Color.primary)
                .frame(width: 220, alignment: .leading)
                .lineLimit(1)
            Spacer()
        }
    }
}

/// Cambios comunes a todas las bases de un servidor.
private struct ServerSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    let window: ManagerWindow
    let ids: [Int64]
    let before: Profile
    @State private var after: Profile
    @State private var password = ""
    @State private var sshSecret = ""
    @State private var error = ""

    init(window: ManagerWindow, ids: [Int64], before: Profile) {
        self.window = window
        self.ids = ids
        self.before = before
        _after = State(initialValue: before)
    }

    var body: some View {
        VStack(alignment: .leading) {
            Text(L("Editar servidor")).font(.headline)
            Text(L("Solo lo que cambie se aplica a sus {} bases registradas. Las contraseñas nuevas se guardan en el llavero.", ids.count))
                .foregroundStyle(.secondary)
            Form {
                TextField(L("Nombre del servidor"), text: $after.hostAlias)
                TextField(L("Servidor"), text: $after.host)
                TextField(L("Puerto"), value: $after.port, format: .number.grouping(.never))
                TextField(L("Usuario"), text: $after.user)
                SecureField(L("Contraseña nueva (vacía: no cambia)"), text: $password)
                Picker("SSL", selection: $after.sslMode) {
                    ForEach(["disable", "prefer", "require", "verify-full"], id: \.self) { Text($0) }
                }
                TunnelFields(profile: $after, secret: $sshSecret, hint: L("Contraseña o frase de la clave (vacía: no cambia)"))
            }
            if !error.isEmpty { Text(error).foregroundStyle(.red) }
            HStack {
                Spacer()
                Button(L("Cancelar")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(L("Guardar servidor")) { save() }.disabled(after.host.isEmpty || after.user.isEmpty)
            }
        }
        .padding()
        .frame(width: 520)
    }

    private func save() {
        do {
            try model.engine.saveServer(ids: ids, before: before, after: after, password: password, sshSecret: sshSecret)
            model.reload()
            model.status = L("Servidor guardado. Las conexiones abiertas lo aplican al reconectar")
            model.choose(window, window.member)
            dismiss()
        } catch let failure { error = Model.text(failure) }
    }
}

struct PasswordsSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    let request: PasswordRequest
    @State private var groups: [PasswordGroup] = []
    @State private var typed: [String] = []
    @State private var error = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(L("Contraseñas por servidor")).font(.headline)
            Text(L("Se guardan en el llavero. Las casillas vacías no cambian nada.")).foregroundStyle(.secondary)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(groups.indices, id: \.self) { i in
                        HStack {
                            Text(groups[i].label).lineLimit(1).help(groups[i].label)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Text(groups[i].ids.count == 1 ? L("1 base") : L("{} bases", groups[i].ids.count)).foregroundStyle(.secondary)
                            SecureField(L("Contraseña"), text: $typed[i]).labelsHidden().frame(width: 200)
                        }
                    }
                }
            }
            .frame(height: min(CGFloat(max(groups.count, 1)) * 32, 360))
            if !error.isEmpty { Text(error).foregroundStyle(.red) }
            HStack {
                Spacer()
                Button(L("Cerrar")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(L("Guardar")) { save() }.disabled(typed.allSatisfy(\.isEmpty))
            }
        }
        .padding()
        .frame(width: 620)
        .onAppear {
            do {
                let found = try model.engine.passwordGroups(only: request.only)
                typed = found.map { _ in "" }
                groups = found
            } catch { model.report(error) }
        }
    }

    private func save() {
        let chosen = groups.indices.map { GroupPassword(ids: groups[$0].ids, password: typed[$0]) }
        do {
            let count = try model.engine.saveGroupPasswords(groups: chosen)
            model.status = L("Contraseña guardada en {} conexiones", count)
            dismiss()
        } catch let failure { error = Model.text(failure) }
    }
}
