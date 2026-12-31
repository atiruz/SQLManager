import SwiftUI

/// Registrar varias bases de un mismo servidor de una vez.
struct WizardSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    @State var server: Profile
    @State private var password = ""
    @State private var sshSecret = ""
    @State private var port = ""
    @State private var databases: [String] = []
    @State private var chosen: Set<String> = []
    @State private var busy = false
    @State private var error = ""

    init(profile: Profile) { _server = State(initialValue: profile) }

    private func registered(_ name: String) -> Bool {
        model.profiles.contains {
            $0.host.lowercased() == server.host.lowercased() && $0.port == server.port && $0.user == server.user && $0.database == name
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(L("Registrar un servidor")).font(.headline)
            Form {
                TextField(L("Alias del servidor"), text: $server.hostAlias)
                TextField(L("Servidor"), text: $server.host)
                TextField(L("Puerto"), text: $port)
                TextField(L("Base inicial"), text: $server.database)
                TextField(L("Usuario"), text: $server.user)
                SecureField(server.id == 0 ? L("Contraseña") : L("Contraseña (vacía: la guardada)"), text: $password)
            }
            if server.sshEnabled {
                Text(L("Por el {} de la conexión de partida: {}", server.httpTunnel ? "proxy" : L("túnel SSH"), server.sshHost)).foregroundStyle(.secondary)
            }
            Button(L("Leer las bases del servidor")) { read() }.disabled(busy)
            if busy { ProgressView().controlSize(.small) }
            if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
            if !databases.isEmpty {
                HStack {
                    Button(L("Todas")) { chosen = Set(databases.filter { !registered($0) }) }
                    Button(L("Ninguna")) { chosen = [] }
                }
                List(databases, id: \.self) { name in
                    Toggle(registered(name) ? L("{}  (ya registrada)", name) : name, isOn: Binding(
                        get: { chosen.contains(name) },
                        set: { if $0 { chosen.insert(name) } else { chosen.remove(name) } }))
                    .disabled(registered(name))
                }
                .frame(height: 200)
            }
            HStack {
                Spacer()
                Button(L("Cancelar")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(L("Registrar {}", chosen.count)) { save() }.disabled(chosen.isEmpty).keyboardShortcut(.defaultAction)
            }
        }
        .padding()
        .frame(width: 520)
        .onAppear { port = String(server.port) }
    }

    private func read() {
        server.port = UInt16(port) ?? 5432
        busy = true
        error = ""
        let (profile, secret, ssh) = (server, password, sshSecret)
        model.background({ try $0.serverDatabases(profile: profile, password: secret, sshSecret: ssh) }) { result in
            busy = false
            switch result {
            case let .success(names): databases = names
            case let .failure(failure): error = Model.text(failure)
            }
        }
    }

    private func save() {
        // Partiendo de un registro existente, su contraseña se copia a los nuevos.
        let source = server.id
        do {
            for name in chosen.sorted() {
                var profile = server
                profile.id = 0
                profile.database = name
                _ = try model.engine.saveProfileFrom(profile: profile, password: password, sshSecret: sshSecret, source: source)
            }
            model.reload()
            model.expanded.insert("s:\(Model.server(server))")
            model.status = L("Conexiones registradas: {}", chosen.count)
            dismiss()
        } catch let failure {
            error = Model.text(failure)
        }
    }
}

struct ImportRequest: Identifiable {
    let id = UUID()
    let path: String
    let preview: ImportPreview
}

struct ImportSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    let request: ImportRequest
    @State private var parts = ImportParts(connections: true, templates: true, favorites: true, settings: false, queries: true)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(L("Importar configuración")).font(.headline)
            Text((request.path as NSString).lastPathComponent).foregroundStyle(.secondary)
            Toggle(L("Conexiones: {} ({} ya registradas)", request.preview.connections, request.preview.existing), isOn: $parts.connections)
            Toggle(L("Consultas y ventanas: {}", request.preview.queries), isOn: $parts.queries)
            Toggle(L("Plantillas de teclado: {}", request.preview.templates), isOn: $parts.templates)
            Toggle(L("Favoritos: {}", request.preview.favorites), isOn: $parts.favorites)
            Toggle(L("Ajustes"), isOn: $parts.settings)
            ForEach(request.preview.notes, id: \.self) { Text($0).font(.caption).foregroundStyle(.secondary) }
            Text(L("Lo existente no se reemplaza. Las contraseñas no vienen en el archivo: se piden a continuación.")).font(.caption)
            HStack {
                Spacer()
                Button(L("Cancelar")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(L("Importar")) { model.importConfig(request.path, parts); dismiss() }.keyboardShortcut(.defaultAction)
            }
        }
        .padding()
        .frame(width: 480)
    }
}
