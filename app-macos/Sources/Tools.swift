import SwiftUI
import AppKit
import UniformTypeIdentifiers

/// Ventana interna de una herramienta sobre una base conectada.
class ToolWindow: InternalWindow {
    let conn: Int64
    /// Con trabajo en curso no se cierra: se perdería el resultado.
    @Published var busy = false
    override var owner: Int64? { conn }

    init(conn: Int64, title: String) {
        self.conn = conn
        super.init(title: title)
    }
}

final class ReportWindow: ToolWindow {
    let kind: ServerReport
    @Published var sections: [DetailSection] = []
    @Published var data: GridModel?
    @Published var shown = 0
    @Published var error = ""
    @Published var filter = ""
    @Published var onlyBlocked = false

    override var icon: String {
        switch kind {
        case .activity: "waveform.path.ecg"
        case .sizes: "chart.bar"
        case .settings: "slider.horizontal.3"
        case .extensions: "puzzlepiece.extension"
        }
    }

    init(conn: Int64, kind: ServerReport, title: String) {
        self.kind = kind
        super.init(conn: conn, title: title)
    }
}

final class SearchWindow: ToolWindow {
    @Published var text = ""
    @Published var rows: [Found] = []
    @Published var message = ""
    override var icon: String { "magnifyingglass" }
}

final class CompareWindow: ToolWindow {
    @Published var source: Int64?
    @Published var target: Int64?
    @Published var result: Comparison?
    @Published var message = ""
    override var icon: String { "arrow.left.arrow.right" }
}

final class ScriptFileWindow: ToolWindow {
    let file: String
    let statements: [String]
    @Published var atomic = true
    @Published var stopOnError = true
    @Published var done: UInt64 = 0
    @Published var log: [String] = []
    var progress: ScriptProgress?
    override var icon: String { "doc.text" }

    init(conn: Int64, file: String, statements: [String], title: String) {
        self.file = file
        self.statements = statements
        super.init(conn: conn, title: title)
    }
}

final class CopyWindow: ToolWindow {
    let table: Object
    @Published var target: Int64?
    @Published var append = false
    @Published var message = ""
    override var icon: String { "doc.on.doc" }

    init(conn: Int64, table: Object) {
        self.table = table
        super.init(conn: conn, title: L("Copiar {}.{}", table.schema, table.name))
    }
}

extension Model {
    /// La base sobre la que actúan las herramientas.
    var toolConnection: Int64? { currentWindow?.owner ?? activeConnection }

    private func database(_ conn: Int64) -> String {
        profiles.first { $0.id == conn }?.database ?? ""
    }

    var connectedProfiles: [Profile] { profiles.filter { connected.contains($0.id) } }

    private func present(_ window: InternalWindow) {
        windows.append(window)
        activeWindow = window.id
    }

    private func reuse(_ match: (InternalWindow) -> Bool) -> Bool {
        guard let open = windows.first(where: match) else { return false }
        activeWindow = open.id
        return true
    }

    func openReport(_ kind: ServerReport) {
        guard let conn = toolConnection else { return }
        if reuse({ ($0 as? ReportWindow).map { $0.conn == conn && $0.kind == kind } == true }) { return }
        let name = switch kind {
        case .activity: L("Actividad")
        case .sizes: L("Tamaños")
        case .settings: L("Parámetros")
        case .extensions: L("Extensiones")
        }
        let window = ReportWindow(conn: conn, kind: kind, title: "\(name) · \(database(conn))")
        present(window)
        loadReport(window)
    }

    func loadReport(_ window: ReportWindow) {
        let (conn, kind) = (window.conn, window.kind)
        window.busy = true
        window.error = ""
        background({ try $0.serverReport(id: conn, kind: kind) }) { result in
            window.busy = false
            switch result {
            case let .success(sections):
                window.sections = sections
                self.showSection(window)
            case let .failure(error): window.error = Self.text(error)
            }
        }
    }

    /// Arma la rejilla del resultado elegido (y, en actividad, el filtro).
    func showSection(_ window: ReportWindow) {
        guard window.kind != .extensions, !window.sections.isEmpty else { window.data = nil; return }
        let section = window.sections[min(window.shown, window.sections.count - 1)]
        var rows = section.rows
        if window.onlyBlocked, let blocked = section.columns.firstIndex(of: "bloqueada_por") {
            rows = rows.filter { !$0[blocked].isEmpty }
        }
        window.data = GridModel(conn: window.conn, grid: ResultGrid(
            columns: section.columns, rows: rows.map { $0.map { Optional($0) } }, count: UInt64(rows.count),
            kinds: section.columns.map { _ in .text }, editable: [], readOnly: "", handle: 0))
    }

    func maintain(_ statement: String) {
        guard let conn = toolConnection else { return }
        script = ScriptRequest(title: L("Mantenimiento de la base"), conn: conn, statements: [statement], transactional: false)
    }

    func backup() {
        guard let conn = toolConnection else { return }
        let panel = NSSavePanel()
        panel.message = "Respaldo de \(database(conn)) en formato personalizado de pg_dump"
        panel.nameFieldStringValue = "\(database(conn)).dump"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        status = L("Respaldando…")
        background({ try $0.backup(id: conn, path: url.path) }) { self.finished($0, L("No se pudo respaldar")) }
    }

    func restore() {
        guard let conn = toolConnection, let profile = profiles.first(where: { $0.id == conn }) else { return }
        let panel = NSOpenPanel()
        panel.message = "Elija un respaldo de pg_dump en formato personalizado"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let alert = NSAlert()
        alert.messageText = L("¿Restaurar en la base «{}» de {}?", profile.database, Self.server(profile))
        alert.informativeText = L("{}\n\nSe ejecuta el SQL contenido en el archivo: use solo respaldos de confianza.", url.path)
        alert.addButton(withTitle: L("Cancelar"))
        alert.addButton(withTitle: L("Restaurar"))
        guard alert.runModal() == .alertSecondButtonReturn else { return }
        status = L("Restaurando…")
        background({ try $0.restore(id: conn, path: url.path) }) { result in
            self.finished(result, L("No se pudo restaurar"))
            self.refreshTree(conn)
        }
    }

    private func finished(_ result: Result<String, Error>, _ failure: String) {
        switch result {
        case let .success(message): status = message
        case let .failure(error):
            report(error)
            let alert = NSAlert()
            alert.messageText = failure
            alert.informativeText = Self.text(error)
            alert.runModal()
        }
    }

    /// Relee los esquemas y los objetos que ya estaban a la vista.
    func refreshTree(_ conn: Int64) {
        guard connected.contains(conn) else { return }
        let prefix = "\(conn)/"
        let loaded = objects.keys.filter { $0.hasPrefix(prefix) }.map { String($0.dropFirst(prefix.count)) }
        background({ engine in
            let schemas = try engine.schemas(id: conn)
            let lists = try loaded.filter { schemas.contains($0) }.map { ($0, try engine.objects(id: conn, schema: $0)) }
            return (schemas, lists)
        }) { result in
            guard case let .success((schemas, lists)) = result else { return }
            self.schemas[conn] = schemas
            for key in loaded { self.objects[prefix + key] = nil }
            for (schema, list) in lists { self.objects[prefix + schema] = list }
        }
    }

    func openSearch() {
        guard let conn = toolConnection else { return }
        if reuse({ $0 is SearchWindow && $0.owner == conn }) { return }
        present(SearchWindow(conn: conn, title: L("Buscar · {}", database(conn))))
    }

    func search(_ window: SearchWindow) {
        let (conn, text) = (window.conn, window.text.trimmingCharacters(in: .whitespaces))
        if text.isEmpty || window.busy { return }
        window.busy = true
        background({ try $0.searchDatabase(id: conn, text: text) }) { result in
            window.busy = false
            switch result {
            case let .success(rows):
                window.rows = rows
                window.message = L("{} resultados. Doble clic para abrir.", rows.count)
            case let .failure(error):
                window.rows = []
                window.message = Self.text(error)
            }
        }
    }

    func openCompare() {
        guard let conn = toolConnection else { return }
        if reuse({ $0 is CompareWindow && $0.owner == conn }) { return }
        let window = CompareWindow(conn: conn, title: L("Comparar bases"))
        window.source = conn
        present(window)
    }

    func compare(_ window: CompareWindow) {
        guard let source = window.source, let target = window.target else { return }
        window.busy = true
        window.result = nil
        window.message = L("Leyendo la estructura de ambas bases…")
        background({ try $0.compareDatabases(source: source, target: target) }) { result in
            window.busy = false
            // Si mientras tanto se cambió la elección, el resultado ya no aplica.
            guard window.source == source, window.target == target else { window.message = ""; return }
            switch result {
            case let .success(diff):
                window.result = diff
                window.message = diff.changes.isEmpty ? L("No se encontraron diferencias.") : L("{} diferencias", diff.changes.count)
            case let .failure(error): window.message = Self.text(error)
            }
        }
    }

    func openScriptFile() {
        guard let conn = toolConnection else { return }
        let panel = NSOpenPanel()
        panel.message = L("Archivo de script SQL")
        panel.allowedContentTypes = ["sql", "txt"].compactMap { UTType(filenameExtension: $0) }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            let statements = try loadScript(path: url.path)
            present(ScriptFileWindow(conn: conn, file: url.path, statements: statements, title: url.lastPathComponent))
        } catch { finished(.failure(error), L("No se pudo leer el script")) }
    }

    func runScript(_ window: ScriptFileWindow) {
        let (conn, statements, atomic, stop) = (window.conn, window.statements, window.atomic, window.stopOnError)
        let progress = ScriptProgress()
        window.progress = progress
        window.busy = true
        window.done = 0
        window.log = []
        let timer = Task { @MainActor in
            while !Task.isCancelled {
                window.done = progress.done()
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
        background({
            try $0.runScript(id: conn, statements: statements, atomic: atomic, stopOnError: stop, progress: progress)
        }) { result in
            timer.cancel()
            window.busy = false
            window.progress = nil
            switch result {
            case let .success(r):
                let end = r.committed ? "" : L(". No se guardó ningún cambio")
                window.done = r.done
                window.log = [L("Sentencias correctas: {}{}", r.done, end)] + r.errors
            case let .failure(error): window.log = [Self.text(error)]
            }
            self.refreshTree(conn)
        }
    }

    func openCopy(_ conn: Int64, _ table: Object) {
        if reuse({ ($0 as? CopyWindow)?.table.oid == table.oid && $0.owner == conn }) { return }
        present(CopyWindow(conn: conn, table: table))
    }

    func copy(_ window: CopyWindow) {
        guard let target = window.target else { return }
        let (conn, table, append) = (window.conn, window.table, window.append)
        window.busy = true
        window.message = ""
        background({
            try $0.copyTable(from: conn, to: target, schema: table.schema, name: table.name, append: append)
        }) { result in
            window.busy = false
            switch result {
            case let .success(message): window.message = message
            case let .failure(error): window.message = L("No se copió nada: {}", Self.text(error))
            }
            self.refreshTree(target)
        }
    }
}

/// Las mismas opciones en la barra superior y en el menú de la aplicación.
struct ToolItems: View {
    @ObservedObject var model: Model

    var body: some View {
        if let conn = model.toolConnection {
            Menu(L("Nuevo objeto")) { NewObjectItems(model: model, conn: conn) }
        }
        Button(L("Crear base de datos…")) {
            if let p = model.databaseTarget { model.databaseRequest = .init(profile: p, dropping: false) }
        }
        .disabled(model.databaseTarget == nil)
        Button(L("Eliminar base de datos…")) {
            if let p = model.databaseTarget { model.databaseRequest = .init(profile: p, dropping: true) }
        }
        .disabled(model.databaseTarget == nil)
        Divider()
        Group {
            Button(L("Actividad y bloqueos…")) { model.openReport(.activity) }
            Button(L("Analizar estadísticas (ANALYZE)…")) { model.maintain("ANALYZE") }
            Button(L("Limpiar y analizar (VACUUM)…")) { model.maintain("VACUUM (ANALYZE)") }
            Menu(L("Análisis")) {
                ForEach(analysisReports(), id: \.name) { report in
                    Button(report.name) {
                        let conn = model.toolConnection
                        model.newTab(sql: report.sql, conn: conn)
                    }
                }
            }
            Divider()
            Button(L("Respaldar base de datos…")) { model.backup() }
            Button(L("Restaurar respaldo…")) { model.restore() }
            Divider()
            Button(L("Buscar en la base…")) { model.openSearch() }
            Button(L("Comparar bases…")) { model.openCompare() }
            Button(L("Ejecutar archivo de script…")) { model.openScriptFile() }
            Divider()
            Button(L("Diagrama de la base")) {
                if let conn = model.toolConnection { model.openDiagram(conn, schema: "public") }
            }
            Button(L("Tamaño de tablas e índices")) { model.openReport(.sizes) }
            Button(L("Extensiones")) { model.openReport(.extensions) }
            Button(L("Parámetros del servidor")) { model.openReport(.settings) }
        }
        .disabled(model.toolConnection == nil)
    }
}

/// La vista de la ventana de herramienta que corresponda.
struct ToolPane: View {
    let window: ToolWindow

    var body: some View {
        if let w = window as? ReportWindow {
            ReportPane(window: w)
        } else if let w = window as? SearchWindow {
            SearchPane(window: w)
        } else if let w = window as? CompareWindow {
            ComparePane(window: w)
        } else if let w = window as? ScriptFileWindow {
            ScriptFilePane(window: w)
        } else if let w = window as? CopyWindow {
            CopyPane(window: w)
        }
    }
}

/// Título, contenido y cierre, iguales en todas las herramientas.
private struct ToolFrame<Content: View>: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: ToolWindow
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(window.title).font(.headline)
                if window.busy { ProgressView().controlSize(.small) }
                Spacer()
                Button(L("Cerrar ventana")) { model.closeWindow(window) }.disabled(window.busy)
            }
            content()
        }
        .padding()
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

struct ReportPane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: ReportWindow

    var body: some View {
        ToolFrame(window: window) {
            HStack {
                Button(L("Actualizar")) { model.loadReport(window) }.disabled(window.busy)
                if window.kind == .activity {
                    Toggle(L("Solo bloqueadas"), isOn: $window.onlyBlocked)
                    if let data = window.data {
                        SessionButtons(conn: window.conn, data: data, reload: { model.loadReport(window) })
                    }
                }
                if window.kind == .extensions {
                    TextField(L("Filtrar"), text: $window.filter).frame(width: 240)
                }
                if window.sections.count > 1 {
                    Picker("", selection: $window.shown) {
                        ForEach(window.sections.indices, id: \.self) { Text(window.sections[$0].title).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .fixedSize()
                }
            }
            if !window.error.isEmpty { Text(window.error).foregroundStyle(.red).textSelection(.enabled) }
            if window.kind == .extensions {
                extensions
            } else if let data = window.data {
                ReportGrid(data: data).id(data.id)
            }
        }
        .onChange(of: window.shown) { model.showSection(window) }
        .onChange(of: window.onlyBlocked) { model.showSection(window) }
    }

    /// Columnas: nombre, versión instalada, versión disponible y descripción.
    private var extensions: some View {
        let rows = (window.sections.first?.rows ?? []).filter {
            window.filter.isEmpty || "\($0[0]) \($0[3])".localizedCaseInsensitiveContains(window.filter)
        }
        return List(rows, id: \.self) { row in
            HStack(spacing: 12) {
                Button(row[1].isEmpty ? L("Instalar") : L("Quitar")) { change(row[0], installed: !row[1].isEmpty) }
                    .frame(width: 80)
                Text(row[0]).frame(width: 180, alignment: .leading)
                Text(row[1].isEmpty ? row[2] : L("instalada {}", row[1])).frame(width: 130, alignment: .leading)
                Text(row[3]).foregroundStyle(.secondary).lineLimit(1).help(row[3])
            }
        }
    }

    private func change(_ name: String, installed: Bool) {
        let quoted = "\"" + name.replacingOccurrences(of: "\"", with: "\"\"") + "\""
        let window = window
        model.script = ScriptRequest(
            title: L("Extensiones"), conn: window.conn,
            statements: ["\(installed ? "DROP" : "CREATE") EXTENSION \(quoted)"],
            done: { model.loadReport(window) })
    }
}

private struct ReportGrid: View {
    @ObservedObject var data: GridModel

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(L("{} filas", data.grid.rows.count)).foregroundStyle(.secondary)
            ResultTable(data: data, revision: data.revision)
        }
    }
}

private struct SessionButtons: View {
    @EnvironmentObject var model: Model
    let conn: Int64
    @ObservedObject var data: GridModel
    let reload: () -> Void

    /// El pid viene del servidor, pero solo se admite como número.
    private var pid: Int32? {
        guard let row = data.selected, data.grid.rows.indices.contains(row) else { return nil }
        return data.grid.rows[row].first.flatMap { $0 }.flatMap { Int32($0) }
    }

    var body: some View {
        Button(L("Cancelar consulta…")) {
            stop("pg_cancel_backend", L("Se cancelará la consulta que está ejecutando."))
        }
        .disabled(pid == nil)
        Button(L("Terminar sesión…")) {
            stop("pg_terminate_backend", L("Se cerrará esa sesión y se revertirá su transacción."))
        }
        .disabled(pid == nil)
    }

    private func stop(_ function: String, _ warning: String) {
        guard let pid else { return }
        model.script = ScriptRequest(
            title: L("Detener sesión"), conn: conn, statements: ["SELECT pg_catalog.\(function)(\(pid))"],
            warning: warning, done: reload)
    }
}

struct SearchPane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: SearchWindow
    @State private var selection: Int?

    private struct Row: Identifiable { let id: Int; let found: Found }

    var body: some View {
        ToolFrame(window: window) {
            HStack {
                TextField(L("Nombre o texto"), text: $window.text)
                    .frame(width: 320)
                    .autocorrectionDisabled()
                    .onSubmit { model.search(window) }
                Button(L("Buscar")) { model.search(window) }.disabled(window.busy)
            }
            Text(L("Nombres de objetos y columnas, comentarios, y el código de vistas y funciones."))
                .foregroundStyle(.secondary)
            Text(window.message)
            Table(window.rows.enumerated().map { Row(id: $0.offset, found: $0.element) }, selection: $selection) {
                TableColumn(L("Tipo"), value: \.found.category)
                TableColumn(L("Nombre")) { Text("\($0.found.object.schema).\($0.found.object.name)") }
                TableColumn(L("Detalle"), value: \.found.detail)
            }
            .contextMenu(forSelectionType: Int.self) { _ in } primaryAction: { ids in
                if let i = ids.first, window.rows.indices.contains(i) {
                    model.describe(window.conn, window.rows[i].object)
                }
            }
        }
    }
}

private struct DatabasePicker: View {
    @EnvironmentObject var model: Model
    let title: String
    @Binding var selection: Int64?
    var excluding: Int64?

    var body: some View {
        Picker(title, selection: $selection) {
            Text(L("elegir…")).tag(Int64?.none)
            ForEach(model.connectedProfiles.filter { $0.id != excluding }, id: \.id) {
                Text("\($0.name) (\($0.database))").tag(Int64?.some($0.id))
            }
        }
        .frame(maxWidth: 520)
    }
}

struct ComparePane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: CompareWindow

    var body: some View {
        ToolFrame(window: window) {
            DatabasePicker(title: L("Modelo (como debe quedar)"), selection: $window.source)
            DatabasePicker(title: L("Destino (lo que se cambiaría)"), selection: $window.target)
            HStack {
                Button(L("Comparar")) { model.compare(window) }
                    .disabled(window.busy || window.source == nil || window.target == nil || window.source == window.target)
                Button(L("Abrir script en el editor")) {
                    if let script = window.result?.script { model.newTab(sql: script, conn: window.target) }
                }
                .disabled(window.result?.script.isEmpty ?? true)
                .help(L("No se ejecuta solo: revíselo antes"))
            }
            Text(L("Compara esquemas, tablas, columnas, restricciones, índices, secuencias, vistas y funciones. Para elegir otra base, conéctela antes."))
                .foregroundStyle(.secondary)
            Text(window.message)
            List(Array((window.result?.changes ?? []).enumerated()), id: \.offset) {
                Text($0.element).textSelection(.enabled)
            }
        }
        .onChange(of: window.source) { window.result = nil; window.message = "" }
        .onChange(of: window.target) { window.result = nil; window.message = "" }
    }
}

struct ScriptFilePane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: ScriptFileWindow

    var body: some View {
        ToolFrame(window: window) {
            Text(window.file).textSelection(.enabled)
            Text(L("{} sentencias. Se ejecutarán en {}.", window.statements.count, target))
            Toggle(L("Todo o nada (una sola transacción)"), isOn: $window.atomic).disabled(window.busy)
            Toggle(L("Detenerse en el primer error"), isOn: $window.stopOnError).disabled(window.busy || window.atomic)
            HStack {
                Button(L("Ejecutar")) { model.runScript(window) }.disabled(window.busy || window.statements.isEmpty)
                if window.busy {
                    Text(L("{} de {}", window.done, window.statements.count))
                    Button(L("Detener")) { window.progress?.stop() }.help(L("Al terminar la sentencia en curso"))
                }
            }
            List(Array(window.log.enumerated()), id: \.offset) {
                Text($0.element).textSelection(.enabled)
            }
        }
    }

    private var target: String {
        guard let p = model.profiles.first(where: { $0.id == window.conn }) else { return "" }
        return L("{} en {}", p.database, Model.server(p))
    }
}

struct CopyPane: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: CopyWindow

    var body: some View {
        ToolFrame(window: window) {
            DatabasePicker(title: L("Destino"), selection: $window.target, excluding: window.conn)
            Toggle(L("Añadir filas si la tabla ya existe"), isOn: $window.append)
            Text(L("Copia columnas, claves, índices y filas. No copia claves foráneas, disparadores ni permisos. El destino debe estar conectado."))
                .foregroundStyle(.secondary)
            Button(L("Copiar")) { model.copy(window) }.disabled(window.busy || window.target == nil)
            Text(window.message).textSelection(.enabled)
        }
    }
}
