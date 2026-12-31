import SwiftUI
import AppKit

@main
struct PgManagerApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var model: Model

    init() {
        // `ssh` puede relanzar este ejecutable para pedir la contraseña.
        if answerAskpass() { exit(0) }
        LanguageChoice.apply()
        do {
            let engine = try Engine.open()
            _model = StateObject(wrappedValue: Model(engine: engine))
        } catch {
            NSAlert(error: error).runModal()
            exit(1)
        }
    }

    var body: some Scene {
        Window("SQLManager", id: "main") {
            ContentView()
                .environmentObject(model)
                .frame(minWidth: 900, minHeight: 560)
                .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in
                    model.save()
                    if let target = Updates.pending { relaunch(target: target) }
                }
                .onAppear {
                    delegate.watchRunKeys { model.execute() }
                    delegate.watchMiddleClick { model.closeHovered() }
                    delegate.warnings = { model.quitWarnings }
                    delegate.watchCloseButton()
                    Updates.check(model, asked: false)
                }
        }
        .commands {
            CommandGroup(replacing: .appInfo) {
                Button(L("Acerca de SQLManager")) { showAbout() }
                Button(L("Buscar actualizaciones…")) { Updates.check(model, asked: true) }
            }
            CommandGroup(replacing: .help) {
                Button(L("Acerca de SQLManager")) { showAbout() }
            }
            CommandGroup(replacing: .newItem) {
                Button(L("Nueva consulta")) { model.newTab() }.keyboardShortcut("n")
                Button(L("Registrar base de datos…")) { model.editing = .init(profile: newProfile()) }
                Button(L("Registrar un servidor completo…")) { model.wizard = .init(profile: newProfile()) }
                Button(L("Usuarios y grupos…")) { model.openCurrentUsers() }
                Divider()
                Button(L("Administrar registros…")) { model.openManager() }
                Button(L("Contraseñas por servidor…")) { model.passwords = .init() }
                if !model.orphanTabs.isEmpty {
                    Button(L("Traer consultas sin conexión ({})", model.orphanTabs.count)) { model.adoptOrphans() }
                }
                Button(L("Importar configuración…")) { model.chooseImport() }
                Button(L("Exportar configuración…")) { model.exportConfig() }
            }
            CommandMenu(L("Herramientas")) {
                Button(L("Buscar acciones…")) { model.showPalette = true }.keyboardShortcut("k")
                Divider()
                ToolItems(model: model)
            }
            CommandMenu(L("Consulta")) {
                // F9 y F5 los atiende el monitor de teclado de la ventana.
                Button(L("Ejecutar (F9)")) { model.execute() }
                Button("Ejecutar ") { model.execute() }.keyboardShortcut(.return)
                Button(L("Cancelar")) { model.cancel() }.keyboardShortcut(".")
                Button(L("Formatear")) { model.format() }.keyboardShortcut("f", modifiers: [.command, .shift])
                Divider()
                Button(L("Confirmar transacción")) { model.finish(commit: true) }
                Button(L("Revertir transacción")) { model.finish(commit: false) }
                Divider()
                Button(L("Resultados en pestaña")) { model.resultsInTab.toggle() }.keyboardShortcut("d")
                Button(L("Historial…")) { model.showHistory = true }.keyboardShortcut("y")
                Divider()
                Button("Plan (EXPLAIN)") { model.launch(.plan) }
                Button(L("Analizar (EXPLAIN ANALYZE)")) { model.launch(.analyze) }
                Button(L("Consultas favoritas…")) { model.showFavorites = true }
                Button(L("Plantillas de teclado…")) { model.showTemplates = true }
                Button(L("Exportar todo…")) { model.launch(.export) }
                Button(L("Nueva tabla…")) { if let conn = model.activeConnection { model.newTable(conn) } }
                    .disabled(model.activeConnection == nil)
            }
        }
    }
}

/// Panel «Acerca de», con el autor de la aplicación.
@MainActor
func showAbout() {
    let centered = NSMutableParagraphStyle()
    centered.alignment = .center
    let credits = NSAttributedString(
        string: L("Administrador de bases de datos PostgreSQL.\nRevisión {}\n\nAplicación hecha por Victor Rommel Zurita.", revision()),
        attributes: [
            .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize),
            .foregroundColor: NSColor.labelColor,
            .paragraphStyle: centered,
        ])
    NSApp.activate(ignoringOtherApps: true)
    NSApp.orderFrontStandardAboutPanel(options: [.credits: credits])
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var monitor: Any?
    private var clicks: Any?
    /// Lo que se perdería al salir.
    var warnings: @MainActor () -> [String] = { [] }

    /// El botón rojo y ⌘W salen de la aplicación: así preguntan antes de que la
    /// ventana desaparezca.
    func watchCloseButton() {
        DispatchQueue.main.async {
            for window in NSApp.windows where window.title == "SQLManager" {
                let button = window.standardWindowButton(.closeButton)
                button?.target = NSApp
                button?.action = #selector(NSApplication.terminate(_:))
            }
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let alert = NSAlert()
        alert.messageText = L("¿Cerrar SQLManager?")
        let lines = MainActor.assumeIsolated { warnings() }
        alert.informativeText = lines.isEmpty ? L("Las consultas escritas se conservan.") : lines.joined(separator: "\n")
        alert.addButton(withTitle: L("Cerrar"))
        alert.addButton(withTitle: L("Cancelar")).keyEquivalent = "\u{1b}"
        if alert.runModal() == .alertFirstButtonReturn { return .terminateNow }
        MainActor.assumeIsolated { Updates.pending = nil }
        return .terminateCancel
    }

    /// El botón central cierra la pestaña o ventana bajo el puntero.
    func watchMiddleClick(_ close: @escaping @MainActor () -> Void) {
        if clicks != nil { return }
        clicks = NSEvent.addLocalMonitorForEvents(matching: .otherMouseUp) { event in
            if event.buttonNumber == 2 { MainActor.assumeIsolated { close() } }
            return event
        }
    }

    /// F9 (o F5) ejecuta aunque el foco no esté en el editor.
    func watchRunKeys(_ run: @escaping @MainActor () -> Void) {
        if monitor != nil { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            let other = event.modifierFlags.intersection([.shift, .option, .control])
            // Códigos de tecla: F9 = 101, F5 = 96.
            guard other.isEmpty, event.keyCode == 101 || event.keyCode == 96 else { return event }
            MainActor.assumeIsolated { run() }
            return nil
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}
