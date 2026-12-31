import SwiftUI
import UniformTypeIdentifiers

/// Estado de la interfaz. Toda la lógica vive en `app-core` (`Engine`).
@MainActor
final class Model: ObservableObject {
    let engine: Engine
    @Published var profiles: [Profile] = []
    @Published var connected: Set<Int64> = []
    @Published var schemas: [Int64: [String]] = [:]
    @Published var objects: [String: [Object]] = [:]
    @Published var tabs: [QueryTab] = []
    @Published var selected: QueryTab.ID?
    @Published var status = L("Doble clic en una conexión para abrirla")
    @Published var editing: Editing?
    /// Fichas de objetos abiertas como ventanas internas.
    @Published var windows: [InternalWindow] = []
    @Published var activeWindow: InternalWindow.ID?
    /// SQL pendiente de revisar, carga de un archivo y permisos.
    @Published var script: ScriptRequest?
    @Published var loading: ObjectTarget?
    @Published var granting: ObjectTarget?
    /// Cambia cuando hay que volver a leer las listas de usuarios.
    @Published var usersRevision = 0
    /// Ramas abiertas del árbol.
    @Published var expanded: Set<String> = []
    @Published var filter = "" { didSet { if !filter.isEmpty { loadAllObjects() } } }
    /// La base marcada en el árbol.
    @Published var marked: Int64?
    /// Base a la que hay que desplazar el árbol.
    @Published var revealed: Int64?
    @Published var wizard: Editing?
    @Published var showImport: ImportRequest?
    @Published var keepResults = UserDefaults.standard.bool(forKey: "keepResults") {
        didSet { UserDefaults.standard.set(keepResults, forKey: "keepResults") }
    }
    /// Lo que está bajo el puntero, para cerrarlo con el botón central.
    var hoveredTab: QueryTab.ID?
    var hoveredQueries: Int64?
    /// Ventanas de consultas cerradas; sus pestañas se conservan.
    @Published var closedQueries: Set<Int64> = []
    var hoveredWindow: InternalWindow.ID?
    @Published var resultsInTab = UserDefaults.standard.object(forKey: "resultsInTab") as? Bool ?? true {
        didSet { UserDefaults.standard.set(resultsInTab, forKey: "resultsInTab") }
    }
    @Published var showHistory = false
    @Published var showFavorites = false
    @Published var showTemplates = false
    @Published var showPalette = false
    @Published var passwords: PasswordRequest?
    @Published var databaseRequest: DatabaseRequest?
    @Published var colorMarks: [Int64: ColorMark] = [:]
    @Published var asking: ParamRequest?
    /// Últimos valores escritos, por nombre de parámetro.
    var paramValues: [String: ParamValue] = [:]

    struct Editing: Identifiable { let id = UUID(); var profile: Profile }

    init(engine: Engine) {
        self.engine = engine
        reload()
        let saved = (try? engine.tabs()) ?? []
        tabs = saved.map { QueryTab(title: $0.title, sql: $0.sql, conn: $0.conn) }
        showSomething(preferred: saved.firstIndex { $0.active }.map { tabs[$0].id })
        // Solo se abre el último servidor usado, con su última base marcada.
        let last = (try? engine.recent())?.first
        if let profile = profiles.first(where: { $0.id == last }) ?? profiles.first {
            marked = profile.id
            expanded.insert("s:\(Self.server(profile))")
        }
    }

    static func server(_ p: Profile) -> String {
        p.hostAlias.isEmpty ? (p.port == 5432 ? p.host : "\(p.host):\(p.port)") : p.hostAlias
    }

    /// Los esquemas de la conexión; los del sistema, solo si su registro lo pide.
    func visibleSchemas(_ id: Int64) -> [String] {
        let system = profiles.first { $0.id == id }?.showSystem ?? false
        return (schemas[id] ?? []).filter { system || ($0 != "pg_catalog" && $0 != "information_schema") }
    }

    private func loadAllObjects() {
        for id in connected {
            for schema in schemas[id] ?? [] where schema != "pg_catalog" && schema != "information_schema" {
                loadObjects(id, schema)
            }
        }
    }

    func closeHovered() {
        if let tab = tabs.first(where: { $0.id == hoveredTab }) {
            close(tab)
        } else if let window = windows.first(where: { $0.id == hoveredWindow }) {
            closeWindow(window)
        } else if let conn = hoveredQueries {
            closeQueries(conn)
        }
        hoveredQueries = nil
        hoveredTab = nil
        hoveredWindow = nil
    }

    func exportConfig() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "SQLManager-config.json"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        save()
        do {
            try engine.exportConfig(path: url.path)
            status = L("Configuración exportada a {}", url.lastPathComponent)
        } catch { report(error) }
    }

    func chooseImport() {
        let panel = NSOpenPanel()
        panel.message = L("Configuración de SQLManager (.json) o de la aplicación anterior (.reg)")
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            showImport = ImportRequest(path: url.path, preview: try engine.previewConfig(path: url.path))
        } catch { report(error) }
    }

    func importConfig(_ path: String, _ parts: ImportParts) {
        // La pestaña vacía de arranque no se guarda ni estorba.
        save()
        do {
            let result = try engine.importConfig(path: path, parts: parts)
            reload()
            for tab in result.tabs where !tabs.contains(where: { $0.sql == tab.sql && $0.conn == tab.conn }) {
                tabs.append(QueryTab(title: tab.title, sql: tab.sql, conn: tab.conn))
            }
            save()
            status = result.message
            if !result.added.isEmpty {
                // Tras cerrarse la hoja de importación.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { self.passwords = .init(only: result.added) }
            }
        } catch { report(error) }
    }

    /// Ejecuta una llamada bloqueante del núcleo fuera del hilo de la interfaz.
    func background<T>(_ work: @escaping (Engine) throws -> T, then: @escaping (Result<T, Error>) -> Void) {
        let engine = self.engine
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try work(engine) }
            DispatchQueue.main.async { then(result) }
        }
    }

    static func text(_ error: Error) -> String {
        if case let EngineError.Failed(message) = error { return message }
        return error.localizedDescription
    }

    func report(_ error: Error) { status = Self.text(error) }

    func reload() {
        do { profiles = try engine.profiles() } catch { report(error) }
        loadColors()
    }

    func connect(_ id: Int64) {
        // Ya conectada: basta con volver a mostrar sus consultas.
        if connected.contains(id) { reveal(id); reopenQueries(id); return }
        reveal(id)
        status = L("Conectando…")
        background({ engine in
            let version = try engine.connect(id: id)
            return (version, try engine.schemas(id: id))
        }) { result in
            switch result {
            case let .success((version, schemas)):
                // Quien mira los usuarios no pierde la ventana al conectar.
                let users = self.currentWindow as? UsersWindow
                defer { if let users { self.activeWindow = users.id } }
                self.closedQueries.remove(id)
                self.connected.insert(id)
                self.schemas[id] = schemas
                self.expanded.formUnion(["d:\(id)", "c:\(id)/public"])
                self.reveal(id)
                self.status = L("Conectado a PostgreSQL {}", version)
                // Se vuelven a ver las pestañas de esta base; si no tiene, se crea una.
                if let own = self.tabs.first(where: { $0.conn == id }) {
                    self.selected = own.id
                    self.activeWindow = nil
                } else {
                    self.newTab(conn: id)
                }
                self.objectWillChange.send()
            case let .failure(error):
                self.report(error)
                // Se ofrece corregir los datos (por ejemplo la contraseña).
                if let profile = self.profiles.first(where: { $0.id == id }) {
                    self.editing = Editing(profile: profile)
                }
            }
        }
    }

    /// Deja la base marcada y a la vista en el árbol.
    func reveal(_ id: Int64) {
        guard let p = profiles.first(where: { $0.id == id }) else { return }
        marked = id
        expanded.insert("s:\(Self.server(p))")
        // El árbol tiene que haber abierto el servidor antes de desplazarse.
        revealed = nil
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { self.revealed = id }
    }

    /// Avisos para la confirmación de salida.
    var quitWarnings: [String] {
        var lines: [String] = []
        if tabs.contains(where: \.running) { lines.append(L("Hay una consulta en ejecución.")) }
        let unsaved = windows.contains { window in
            if let role = window as? RoleWindow { return role.dirty }
            if let design = window as? DesignWindow { return design.dirty }
            guard let object = window as? ObjectWindow else { return false }
            return object.code != object.loaded || object.sequence != object.original || object.data?.isEditing == true
        }
        if unsaved { lines.append(L("Hay cambios sin guardar en una ventana abierta: se perderán.")) }
        if profiles.contains(where: { connected.contains($0.id) && $0.manualCommit }) {
            lines.append(L("Lo que no haya confirmado en las transacciones se revertirá."))
        }
        return lines
    }

    func disconnect(_ id: Int64) {
        windows.removeAll { $0.owner == id }
        if !windows.contains(where: { $0.id == activeWindow }) { activeWindow = nil }
        closedQueries.remove(id)
        engine.disconnect(id: id)
        connected.remove(id)
        schemas[id] = nil
        objects = objects.filter { !$0.key.hasPrefix("\(id)/") }
        status = L("Desconectado")
        save()
        showSomething(preferred: selected)
    }

    /// Solo las de bases conectadas. Las demás, incluidas las que no tienen
    /// conexión, se conservan sin mostrarse.
    var visibleTabs: [QueryTab] { tabs.filter { $0.conn.map(connected.contains) ?? false } }

    /// Consultas guardadas que no pertenecen a ninguna conexión.
    var orphanTabs: [QueryTab] { tabs.filter { $0.conn == nil && !$0.sql.isEmpty } }

    func adoptOrphans() {
        guard let conn = activeConnection ?? connected.first else {
            status = L("Primero conéctese a una base de datos")
            return
        }
        let found = orphanTabs
        for tab in found { tab.conn = conn }
        closedQueries.remove(conn)
        activeWindow = nil
        selected = found.first?.id ?? selected
        status = L("{} consultas traídas a {}", found.count, windowName(conn))
        save()
    }

    /// Las de las ventanas de consultas que siguen abiertas.
    private var openTabs: [QueryTab] { visibleTabs.filter { !isClosed($0.conn) } }

    func isClosed(_ conn: Int64?) -> Bool { conn.map(closedQueries.contains) ?? false }

    /// La base de la consulta a la vista o, sin ninguna, la marcada en el árbol.
    var activeConnection: Int64? {
        current?.conn ?? marked.flatMap { connected.contains($0) ? $0 : nil }
    }

    func closeQueries(_ conn: Int64) {
        if tabs.contains(where: { $0.conn == conn && $0.results.contains(where: \.isEditing) }) {
            status = L("Confirme o cancele la fila en edición antes de cerrar la ventana")
            return
        }
        closedQueries.insert(conn)
        if current?.conn == conn {
            selected = openTabs.first?.id
            if selected == nil && activeWindow == nil { activeWindow = windows.last?.id }
        }
        status = L("Ventana cerrada. Doble clic en la base para volver a abrirla")
        save()
    }

    func reopenQueries(_ conn: Int64) {
        closedQueries.remove(conn)
        activeWindow = nil
        if let tab = visibleTabs.first(where: { $0.conn == conn }) {
            if current?.conn != conn { selected = tab.id }
        } else {
            newTab(conn: conn)
        }
    }

    private func showSomething(preferred: QueryTab.ID?) {
        selected = openTabs.first { $0.id == preferred }?.id ?? openTabs.first?.id
    }

    func loadObjects(_ id: Int64, _ schema: String) {
        let key = "\(id)/\(schema)"
        if objects[key] != nil { return }
        background({ try $0.objects(id: id, schema: schema) }) { result in
            switch result {
            case let .success(list): self.objects[key] = list
            case let .failure(error): self.report(error)
            }
        }
    }

    func describe(_ id: Int64, _ object: Object) {
        let title = "\(object.schema).\(displayName(name: object.name))"
        if let open = windows.first(where: { $0.owner == id && $0 is ObjectWindow && $0.title == title }) {
            activeWindow = open.id
            return
        }
        background({ try $0.describe(id: id, object: object) }) { result in
            switch result {
            case let .success(d):
                let window = ObjectWindow(conn: id, object: object, title: title, description: d)
                self.windows.append(window)
                self.activeWindow = window.id
            case let .failure(error): self.report(error)
            }
        }
    }

    var currentWindow: InternalWindow? { windows.first { $0.id == activeWindow } }

    func closeWindow(_ window: InternalWindow) {
        if (window as? RoleWindow)?.dirty == true {
            activeWindow = window.id
            status = L("Hay cambios sin guardar: guárdelos o use «Descartar y cerrar»")
            return
        }
        if (window as? ToolWindow)?.busy == true {
            status = L("Espere a que termine antes de cerrar la ventana")
            return
        }
        if (window as? DesignWindow)?.dirty == true {
            activeWindow = window.id
            status = L("Hay cambios sin aplicar: revise el SQL o use «Descartar y cerrar»")
            return
        }
        if (window as? ObjectWindow)?.data?.isEditing == true {
            status = L("Confirme o cancele la fila en edición antes de cerrar la ventana")
            return
        }
        windows.removeAll { $0.id == window.id }
        if activeWindow == window.id { activeWindow = nil }
    }

    /// Pestañas de la ventana de consultas actual (una ventana por base).
    var currentTabs: [QueryTab] { visibleTabs.filter { $0.conn == current?.conn } }

    /// Bases que tienen ventana de consultas.
    var queryWindows: [Int64?] {
        var seen: [Int64?] = []
        for tab in openTabs where !seen.contains(tab.conn) { seen.append(tab.conn) }
        return seen
    }

    func windowName(_ conn: Int64?) -> String {
        guard let p = profiles.first(where: { $0.id == conn }) else { return L("Consultas") }
        let server = p.port == 5432 ? p.host : "\(p.host):\(p.port)"
        return L("Consultas · {} en {}", p.database, server)
    }

    func showQueries(_ conn: Int64?) {
        activeWindow = nil
        if current?.conn != conn { selected = visibleTabs.first { $0.conn == conn }?.id ?? selected }
    }

    // MARK: - Administración

    var serverNames: [String] { Set(profiles.map(Self.server)).sorted() }

    /// Las bases de un servidor, con «postgres» primero.
    func profiles(of server: String) -> [Profile] {
        profiles.filter { Self.server($0) == server }
            .sorted { ($0.database == "postgres" ? 0 : 1, $0.id) < ($1.database == "postgres" ? 0 : 1, $1.id) }
    }

    func connectServer(_ server: String) {
        if let p = profiles(of: server).first { connect(p.id) }
    }

    /// Los del servidor de la base que se está usando o está marcada.
    func openCurrentUsers() {
        guard let p = profiles.first(where: { $0.id == (current?.conn ?? marked) }) else {
            status = L("Elija primero una base en el árbol")
            return
        }
        openUsers(Self.server(p))
    }

    func openUsers(_ server: String) {
        if let open = windows.first(where: { ($0 as? UsersWindow)?.server == server }) {
            activeWindow = open.id
            return
        }
        let window = UsersWindow(server: server)
        windows.append(window)
        activeWindow = window.id
    }

    func openRole(_ conn: Int64, _ role: Role?, login: Bool, in list: UserList) {
        if let role, let open = windows.first(where: { $0.owner == conn && ($0 as? RoleWindow)?.original?.oid == role.oid }) {
            activeWindow = open.id
            return
        }
        let window = RoleWindow(conn: conn, role: role, login: login, list: list)
        windows.append(window)
        activeWindow = window.id
    }

    /// Cierra la ficha de un rol sin preguntar, y vuelve a la lista.
    func discard(_ window: InternalWindow) {
        windows.removeAll { $0.id == window.id }
        if activeWindow == window.id {
            activeWindow = window is RoleWindow ? windows.first { $0 is UsersWindow }?.id : nil
        }
    }

    /// Tras cargar un archivo, la página de datos se vuelve a leer.
    func dataChanged(_ target: ObjectTarget) {
        for case let window as ObjectWindow in windows
        where window.conn == target.conn && window.object.oid == target.object.oid && window.data?.isEditing != true {
            window.data = nil
            window.revision += 1
        }
    }

    // MARK: - Objetos

    func compile(_ window: ObjectWindow, commit: Bool) {
        let (conn, oid) = (window.conn, window.object.oid)
        let (loaded, text) = (window.loaded, window.code)
        window.busy = true
        window.outcome = nil
        background({ try $0.compileRoutine(id: conn, oid: oid, loaded: loaded, text: text, commit: commit) }) { result in
            window.busy = false
            switch result {
            case let .success(done):
                window.outcome = done
                self.status = done.message.components(separatedBy: "\n").first ?? ""
                // Guardada: se vuelve a leer para seguir editando sobre lo nuevo.
                if commit && done.ok { self.refresh(window) }
            case let .failure(error): self.report(error)
            }
        }
    }

    func refresh(_ window: ObjectWindow) {
        let (conn, object) = (window.conn, window.object)
        background({ try $0.describe(id: conn, object: object) }) { result in
            guard case let .success(d) = result else { return }
            window.description = d
            window.loaded = d.ddl
            window.code = d.ddl
            window.sequence = nil
            window.original = nil
            window.data = nil
            window.revision += 1
            self.loadSequence(window)
        }
    }

    func loadSequence(_ window: ObjectWindow) {
        guard window.object.kind == .sequence, window.sequence == nil else { return }
        let (conn, oid) = (window.conn, window.object.oid)
        background({ try $0.loadSequence(id: conn, oid: oid) }) { result in
            switch result {
            case let .success(s):
                window.original = s
                window.sequence = s
            case let .failure(error): self.report(error)
            }
        }
    }

    /// Prepara el SQL de los cambios; se ejecuta solo al confirmarlo.
    func reviewSequence(_ window: ObjectWindow) {
        guard let before = window.original, let after = window.sequence else { return }
        do {
            window.pending = try engine.sequenceChanges(before: before, after: after)
            if window.pending.isEmpty { status = L("No hay cambios") }
        } catch { report(error) }
    }

    func applySequence(_ window: ObjectWindow) {
        let (conn, statements) = (window.conn, window.pending)
        window.pending = []
        background({ try $0.applyChanges(id: conn, statements: statements) }) { result in
            switch result {
            case .success:
                self.status = L("Secuencia modificada")
                // Si cambió de nombre, la ficha anterior ya no sirve.
                if window.sequence?.name != window.original?.name || window.sequence?.schema != window.original?.schema {
                    self.closeWindow(window)
                    self.objects = self.objects.filter { !$0.key.hasPrefix("\(conn)/") }
                } else {
                    self.refresh(window)
                }
            case let .failure(error): self.report(error)
            }
        }
    }

    // MARK: - Consultas

    var current: QueryTab? { tabs.first { $0.id == selected } }

    func newTab(sql: String = "", conn: Int64? = nil) {
        let used = tabs.compactMap { Int($0.title) }.max() ?? 0
        guard let target = conn ?? current?.conn ?? marked.flatMap({ connected.contains($0) ? $0 : nil }) ?? connected.first
        else {
            status = L("Primero conéctese a una base de datos")
            return
        }
        closedQueries.remove(target)
        let tab = QueryTab(title: "\(used + 1)", sql: sql, conn: target)
        tabs.append(tab)
        selected = tab.id
        activeWindow = nil
    }

    /// Borrar SQL escrito se confirma; las pestañas vacías, no.
    func close(_ tab: QueryTab) {
        if tab.running {
            status = L("Espere a que termine la consulta, o cancélela, antes de cerrar la pestaña")
            return
        }
        if !tab.sql.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            let alert = NSAlert()
            alert.messageText = L("¿Borrar esta consulta? El SQL escrito se pierde.")
            alert.informativeText = L("Lo ya ejecutado sigue en el historial.")
            alert.addButton(withTitle: L("Borrar")).hasDestructiveAction = true
            alert.addButton(withTitle: L("Cancelar")).keyEquivalent = "\u{1b}"
            guard alert.runModal() == .alertFirstButtonReturn else { return }
        }
        tabs.removeAll { $0.id == tab.id }
        showSomething(preferred: selected == tab.id ? visibleTabs.last?.id : selected)
        save()
    }

    /// Lo seleccionado o, si no hay selección, toda la pestaña.
    var currentText: String {
        guard let tab = current else { return "" }
        let text = tab.selection.isEmpty ? tab.sql : tab.selection
        return text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "" : text
    }

    func openOffline(_ sql: String, title: String? = nil) {
        guard !connected.isEmpty else {
            status = L("Conéctese a una base de datos para abrir la consulta")
            return
        }
        newTab(sql: sql)
        if let title { current?.title = title }
        save()
    }

    /// Ejecuta lo seleccionado o, si no hay selección, todo el texto.
    func execute() {
        // En la ficha de una función, F9 comprueba la sintaxis.
        if let window = currentWindow {
            if let window = window as? ObjectWindow, window.object.kind == .function, !busyWithDialog {
                compile(window, commit: false)
            }
            return
        }
        launch(.run)
    }

    private var busyWithDialog: Bool {
        editing != nil || passwords != nil || showPalette || databaseRequest != nil || showHistory || showFavorites || showTemplates || asking != nil || script != nil || loading != nil || granting != nil
    }

    /// Si la consulta tiene `:parámetros` los pide antes; si no, la lanza.
    func launch(_ action: QueryAction) {
        guard !busyWithDialog, currentWindow == nil, let tab = current, !tab.running else { return }
        guard let conn = tab.conn, connected.contains(conn) else {
            status = L("Primero conéctese a una base de datos")
            return
        }
        if action == .run && tab.results.contains(where: \.isEditing) {
            status = L("Confirme o cancele la fila en edición antes de ejecutar otra consulta")
            return
        }
        let text = currentText
        if text.isEmpty { return }
        let names = parameterNames(text: text)
        if names.isEmpty {
            perform(action, text, in: tab)
        } else {
            asking = ParamRequest(tab: tab.id, action: action, sql: text, names: names)
        }
    }

    func answer(_ request: ParamRequest, _ values: [ParamValue]) {
        for value in values { paramValues[value.name] = value }
        // La pestaña es la que pidió los valores, aunque se haya cambiado.
        guard let tab = tabs.first(where: { $0.id == request.tab }) else { return }
        perform(request.action, applyParameters(text: request.sql, values: values), in: tab)
    }

    private func perform(_ action: QueryAction, _ text: String, in tab: QueryTab) {
        guard let conn = tab.conn, connected.contains(conn) else {
            status = L("La conexión está cerrada")
            return
        }
        if action == .export {
            // Tras cerrarse la hoja de parámetros, si la hubo.
            DispatchQueue.main.async { self.exportAll(conn, text) }
            return
        }
        tab.running = true
        save()
        if action != .run {
            explain(conn, text, execute: action == .analyze, in: tab)
            return
        }
        status = L("Ejecutando…")
        background({ try $0.execute(id: conn, statement: text) }) { result in
            tab.running = false
            switch result {
            case let .success(run):
                let new = run.results.filter { !$0.columns.isEmpty }.map { GridModel(conn: conn, grid: $0) }
                tab.results = self.keepResults ? tab.results + new : new
                tab.shown = max(0, tab.results.count - 1)
                // Un plan no se borra por una sentencia que no muestra nada.
                if !new.isEmpty { tab.plan = nil }
                tab.messages = run.messages
                tab.failed = run.failed
                tab.showResults = !new.isEmpty
                self.status = run.failed ? L("La consulta terminó con error") : L("Correcto")
            case let .failure(error):
                tab.messages = Self.text(error)
                tab.failed = true
                self.report(error)
            }
        }
    }

    /// Todas las filas de la consulta, a Excel, CSV o INSERT según la extensión.
    func exportAll(_ conn: Int64, _ query: String) {
        let panel = NSSavePanel()
        panel.message = L("Todas las filas: .xlsx, .csv o .sql (sentencias INSERT)")
        panel.nameFieldStringValue = "datos.xlsx"
        panel.allowedContentTypes = ["xlsx", "csv", "sql"].compactMap { UTType(filenameExtension: $0) }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        status = L("Exportando…")
        background({ try $0.exportQuery(id: conn, query: query, path: url.path) }) { result in
            switch result {
            case .success: self.status = L("Exportado a {}", url.path)
            case let .failure(error):
                self.report(error)
                NSAlert(error: NSError(domain: "SQLManager", code: 1, userInfo: [
                    NSLocalizedDescriptionKey: L("No se pudo exportar"), NSLocalizedRecoverySuggestionErrorKey: Self.text(error),
                ])).runModal()
            }
        }
    }

    private func explain(_ conn: Int64, _ text: String, execute: Bool, in tab: QueryTab) {
        status = execute ? L("Analizando…") : L("Obteniendo el plan…")
        background({ try $0.explain(id: conn, statement: text, execute: execute) }) { result in
            tab.running = false
            switch result {
            case let .success(lines):
                tab.plan = lines
                tab.messages = L("Plan obtenido")
                tab.failed = false
                tab.showResults = true
                self.status = L("Plan obtenido")
            case let .failure(error):
                tab.plan = nil
                tab.messages = Self.text(error)
                tab.failed = true
                tab.showResults = false
                self.report(error)
            }
        }
    }

    func cancel() {
        guard let conn = current?.conn else { return }
        background({ try $0.cancel(id: conn) }) { if case let .failure(e) = $0 { self.report(e) } }
    }

    func finish(commit: Bool) {
        guard let conn = current?.conn else { return }
        background({ commit ? try $0.commit(id: conn) : try $0.rollback(id: conn) }) { result in
            switch result {
            case .success: self.status = commit ? L("Transacción confirmada") : L("Transacción revertida")
            case let .failure(error): self.report(error)
            }
        }
    }

    func format() {
        guard let tab = current else { return }
        tab.sql = formatSql(text: tab.sql)
    }

    func save() {
        let kept = tabs.filter { $0.conn != nil || !$0.sql.isEmpty }
        let saved = kept.map { SavedTab(title: $0.title, sql: $0.sql, conn: $0.conn, active: $0.id == selected) }
        do { try engine.saveTabs(tabs: saved) } catch { report(error) }
    }
}

/// Una pestaña de consulta.
final class QueryTab: ObservableObject, Identifiable {
    let id = UUID()
    @Published var title: String
    @Published var sql: String
    @Published var conn: Int64?
    @Published var results: [GridModel] = []
    @Published var shown = 0
    @Published var plan: [PlanStep]?
    @Published var messages = ""
    @Published var failed = false
    @Published var running = false
    /// Con resultados en pestaña, cuál de las dos vistas se ve.
    @Published var showResults = false
    /// Texto seleccionado en el editor; no se publica para no redibujar.
    var selection = ""

    init(title: String, sql: String, conn: Int64?) {
        self.title = title
        self.sql = sql
        self.conn = conn
    }
}

/// Un objeto sobre el que actúa un diálogo.
struct ObjectTarget: Identifiable {
    let id = UUID()
    let conn: Int64
    let object: Object
}

/// Ventana interna, con su botón en la barra inferior.
class InternalWindow: ObservableObject, Identifiable {
    let id = UUID()
    @Published var title: String
    /// La conexión sin la que no tiene sentido; se cierra con ella.
    var owner: Int64? { nil }
    var icon: String { "tablecells" }
    init(title: String) { self.title = title }
}

final class UsersWindow: InternalWindow {
    @Published var server: String
    override var icon: String { "person.2" }
    init(server: String) {
        self.server = server
        super.init(title: L("Usuarios · {}", server))
    }
}

final class RoleWindow: InternalWindow {
    struct Form: Equatable {
        var role: Role
        var password = ""
        /// Bases con `CONNECT` concedido al rol.
        var access: [String] = []
    }

    let conn: Int64
    /// Vacío al crear uno nuevo.
    let original: Role?
    let groups: [String]
    let databases: [Database]
    let opened: Form
    @Published var form: Form
    override var owner: Int64? { conn }
    override var icon: String { opened.role.login ? "person" : "person.2" }
    var dirty: Bool { form != opened }

    init(conn: Int64, role: Role?, login: Bool, list: UserList) {
        self.conn = conn
        original = role
        groups = list.roles.map(\.name)
        databases = list.databases
        let start = role ?? Role(name: "", login: login, superuser: false, createDb: false, createRole: false,
                                 connectionLimit: -1, validUntil: "", memberOf: [], inherit: true, oid: 0)
        let access = role.map { r in list.databases.filter { $0.granted.contains(r.name) }.map(\.name) } ?? []
        opened = Form(role: start, access: access)
        form = opened
        super.init(title: role?.name ?? (login ? L("Usuario nuevo") : L("Grupo nuevo")))
    }
}

/// La ficha de un objeto, abierta como ventana interna.
final class ObjectWindow: InternalWindow {
    let conn: Int64
    let object: Object
    override var owner: Int64? { conn }
    @Published var description: Description
    /// La función en edición y su definición tal como se leyó.
    @Published var code: String
    var loaded: String
    @Published var outcome: CompileResult?
    @Published var busy = false
    @Published var sequence: SequenceProps?
    var original: SequenceProps?
    @Published var pending: [String] = []
    /// Cambia al releer el objeto.
    @Published var revision = 0
    @Published var page: String
    @Published var data: GridModel?
    @Published var dataError = ""

    init(conn: Int64, object: Object, title: String, description: Description) {
        self.object = object
        code = description.ddl
        loaded = description.ddl
        self.conn = conn
        self.description = description
        page = object.kind == .sequence ? L("Propiedades") : (description.columns.isEmpty ? "DDL" : L("Campos"))
        super.init(title: title)
    }
}
