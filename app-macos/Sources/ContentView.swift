import SwiftUI

struct ContentView: View {
    @EnvironmentObject var model: Model
    @AppStorage("theme") private var theme = "sistema"
    @State private var language = LanguageChoice.saved

    /// Las opciones de la aplicación, siempre a la vista.
    private var topBar: some View {
        HStack(spacing: 8) {
            Button { model.editing = .init(profile: newProfile()) } label: { Label(L("Registrar"), systemImage: "plus") }
            Button { if let id = model.activeConnection { model.disconnect(id) } } label: {
                Label(L("Desconectar"), systemImage: "xmark.circle")
            }
            .disabled(model.activeConnection == nil)
            Divider().frame(height: 16)
            Button { model.newTab() } label: { Label(L("Nueva consulta"), systemImage: "square.and.pencil") }
                .help("⌘N")
            Button { model.showHistory = true } label: { Label(L("Historial"), systemImage: "clock") }
                .help("⌘Y")
            Divider().frame(height: 16)
            Menu {
                ToolItems(model: model)
            } label: {
                Label(L("Herramientas"), systemImage: "wrench.and.screwdriver")
            }
            .fixedSize()
            Menu {
                Button(L("Registrar un servidor completo…")) { model.wizard = .init(profile: newProfile()) }
                Button(L("Administrar registros…")) { model.openManager() }
                Button(L("Contraseñas por servidor…")) { model.passwords = .init() }
                if !model.orphanTabs.isEmpty {
                    Button(L("Traer consultas sin conexión ({})", model.orphanTabs.count)) { model.adoptOrphans() }
                }
                Button(L("Importar configuración…")) { model.chooseImport() }
                Button(L("Exportar configuración…")) { model.exportConfig() }
                Button(L("Usuarios y grupos…")) { model.openCurrentUsers() }
                Button(L("Consultas favoritas…")) { model.showFavorites = true }
                Button(L("Plantillas de teclado…")) { model.showTemplates = true }
                Button(L("Nueva tabla…")) { if let conn = model.activeConnection { model.newTable(conn) } }
                    .disabled(model.activeConnection == nil)
                Picker(L("Tema"), selection: $theme) {
                    Text(L("Del sistema")).tag("sistema")
                    Text(L("Claro")).tag("claro")
                    Text(L("Oscuro")).tag("oscuro")
                }
                Picker(L("Idioma"), selection: $language) {
                    Text(L("Del sistema")).tag("")
                    Text("Español").tag("es")
                    Text("English").tag("en")
                }
                Button(L("Buscar actualizaciones…")) { Updates.check(model, asked: true) }
            } label: {
                Label(L("Configuración"), systemImage: "gearshape")
            }
            .fixedSize()
            Spacer(minLength: 0)
        }
        .controlSize(.small)
        .lineLimit(1)
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
    }

    var body: some View {
        NavigationSplitView {
            Sidebar().navigationSplitViewColumnWidth(min: 220, ideal: 280)
        } detail: {
            VStack(spacing: 0) {
                topBar
                Divider()
                // Franja con el color de la base en la que se está trabajando.
                if let color = model.color(model.currentWindow?.owner ?? model.activeConnection) {
                    color.frame(height: 3)
                }
                if model.connected.isEmpty && model.windows.isEmpty {
                    WelcomeView().frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    if let window = model.currentWindow {
                        Group {
                            if let object = window as? ObjectWindow {
                                ObjectPane(window: object)
                            } else if let users = window as? UsersWindow {
                                UsersPane(window: users)
                            } else if let role = window as? RoleWindow {
                                RolePane(window: role)
                            } else if let design = window as? DesignWindow {
                                DesignPane(window: design)
                            } else if let manager = window as? ManagerWindow {
                                ManagerPane(window: manager)
                            } else if let diagram = window as? DiagramWindow {
                                DiagramPane(window: diagram)
                            } else if let tool = window as? ToolWindow {
                                ToolPane(window: tool)
                            }
                        }
                        .id(window.id)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else if let tab = model.current {
                        QueryView(tab: tab).id(tab.id)
                    } else {
                        Text(L("No hay ventanas abiertas. Doble clic en una base o «Nueva consulta»."))
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                    Divider()
                    WindowBar()
                }
                Divider()
                Text(model.status)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
            }
        }
        .sheet(item: $model.editing) { ConnectionSheet(profile: $0.profile) }
        .sheet(isPresented: $model.showHistory) { HistorySheet() }
        .sheet(item: $model.wizard) { WizardSheet(profile: $0.profile) }
        .sheet(item: $model.showImport) { ImportSheet(request: $0) }
        .sheet(item: $model.script) { ReviewSheet(request: $0) }
        .sheet(item: $model.asking) { ParamSheet(request: $0) }
        .sheet(isPresented: $model.showFavorites) { FavoritesSheet() }
        .sheet(isPresented: $model.showTemplates) { TemplatesSheet() }
        .sheet(isPresented: $model.showPalette) { PaletteSheet() }
        .sheet(item: $model.passwords) { PasswordsSheet(request: $0) }
        .sheet(item: $model.databaseRequest) { DatabaseSheet(request: $0) }
        .sheet(item: $model.loading) { LoadSheet(target: $0) }
        .sheet(item: $model.granting) { GrantsSheet(target: $0) }
        .onChange(of: language) { _, choice in
            LanguageChoice.save(choice)
            model.status = L("El idioma cambia al volver a abrir SQLManager.")
        }
        .preferredColorScheme(theme == "claro" ? .light : theme == "oscuro" ? .dark : nil)
    }
}

struct TabBar: View {
    @EnvironmentObject var model: Model

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 4) {
                ForEach(model.currentTabs) { TabButton(tab: $0) }
                Button { model.newTab() } label: { Image(systemName: "plus") }
                    .buttonStyle(.borderless)
            }
            .padding(6)
        }
    }
}

struct TabButton: View {
    @EnvironmentObject var model: Model
    @ObservedObject var tab: QueryTab
    @State private var renaming = false
    @State private var name = ""

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: "terminal").font(.caption)
            Text(tab.title)
            Button { model.close(tab) } label: { Image(systemName: "xmark").font(.caption2) }
                .buttonStyle(.plain)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 3)
        .background(model.selected == tab.id ? Color.accentColor.opacity(0.25) : Color.clear, in: RoundedRectangle(cornerRadius: 6))
        .contentShape(Rectangle())
        .onHover { model.hoveredTab = $0 ? tab.id : nil }
        .onTapGesture(count: 2) { name = tab.title; renaming = true }
        .onTapGesture { model.selected = tab.id }
        .contextMenu {
            Button(L("Cambiar nombre…")) { name = tab.title; renaming = true }
            Button(L("Cerrar")) { model.close(tab) }
        }
        .alert(L("Nombre de la pestaña"), isPresented: $renaming) {
            TextField(L("Nombre"), text: $name)
            Button(L("Guardar")) { if !name.isEmpty { tab.title = name; model.save() } }
            Button(L("Cancelar"), role: .cancel) {}
        }
    }
}

/// Observa la ventana: su título puede cambiar.
struct WindowTitle: View {
    @ObservedObject var window: InternalWindow

    var body: some View {
        Image(systemName: window.icon).font(.caption)
        Text(window.title)
    }
}

/// Barra inferior: una ventana de consultas por base y una por objeto abierto.
struct WindowBar: View {
    @EnvironmentObject var model: Model

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(model.queryWindows, id: \.self) { conn in
                    HStack(spacing: 4) {
                        MarkDot(color: model.color(conn))
                        Image(systemName: "terminal").font(.caption)
                        Text(model.windowName(conn))
                        if let conn {
                            Button { model.closeQueries(conn) } label: { Image(systemName: "xmark").font(.caption2) }
                                .buttonStyle(.plain)
                                .help(L("Cerrar ventana"))
                        }
                    }
                    .contentShape(Rectangle())
                    .onHover { model.hoveredQueries = $0 ? conn : nil }
                    .onTapGesture { model.showQueries(conn) }
                    .contextMenu {
                        if let conn {
                            Button(L("Cerrar ventana")) { model.closeQueries(conn) }
                            Button(L("Desconectar la base (cierra todas sus ventanas)")) { model.disconnect(conn) }
                        }
                    }
                    .modifier(WindowChip(selected: model.activeWindow == nil && model.current?.conn == conn))
                }
                ForEach(model.windows) { window in
                    HStack(spacing: 4) {
                        MarkDot(color: model.color(window.owner))
                        WindowTitle(window: window)
                        Button { model.closeWindow(window) } label: { Image(systemName: "xmark").font(.caption2) }
                            .buttonStyle(.plain)
                    }
                    .contentShape(Rectangle())
                    .onHover { model.hoveredWindow = $0 ? window.id : nil }
                    .onTapGesture { model.activeWindow = window.id }
                    .modifier(WindowChip(selected: model.activeWindow == window.id))
                }
            }
            .padding(6)
        }
        .background(Color(nsColor: .windowBackgroundColor))
    }
}

struct WindowChip: ViewModifier {
    let selected: Bool
    func body(content: Content) -> some View {
        content
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(selected ? Color.accentColor.opacity(0.3) : Color.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 6))
    }
}
