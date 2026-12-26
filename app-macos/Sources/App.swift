import SwiftUI
import AppKit

@main
struct PgManagerApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var model: Model

    init() {
        // `ssh` puede relanzar este ejecutable para pedir la contraseña.
        if answerAskpass() { exit(0) }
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
                }
                .onAppear {
                    delegate.watchRunKeys { model.execute() }
                    delegate.watchMiddleClick { model.closeHovered() }
                    delegate.warnings = { model.quitWarnings }
                    delegate.watchCloseButton()
                }
        }
        .commands {
            CommandGroup(replacing: .appInfo) {
                Button("Acerca de SQLManager") { showAbout() }
            }
            CommandGroup(replacing: .help) {
                Button("Acerca de SQLManager") { showAbout() }
            }
            CommandGroup(replacing: .newItem) {
                Button("Nueva consulta") { model.newTab() }.keyboardShortcut("n")
                Button("Registrar base de datos…") { model.editing = .init(profile: newProfile()) }
                Button("Registrar un servidor completo…") { model.wizard = .init(profile: newProfile()) }
                Button("Usuarios y grupos…") { model.openCurrentUsers() }
                Divider()
                Button("Administrar registros…") { model.openManager() }
                Button("Contraseñas por servidor…") { model.passwords = .init() }
                if !model.orphanTabs.isEmpty {
                    Button("Traer consultas sin conexión (\(model.orphanTabs.count))") { model.adoptOrphans() }
                }
                Button("Importar configuración…") { model.chooseImport() }
                Button("Exportar configuración…") { model.exportConfig() }
            }
            CommandMenu("Herramientas") {
                Button("Buscar acciones…") { model.showPalette = true }.keyboardShortcut("k")
                Divider()
                ToolItems(model: model)
            }
            CommandMenu("Consulta") {
                // F9 y F5 los atiende el monitor de teclado de la ventana.
                Button("Ejecutar (F9)") { model.execute() }
                Button("Ejecutar ") { model.execute() }.keyboardShortcut(.return)
                Button("Cancelar") { model.cancel() }.keyboardShortcut(".")
                Button("Formatear") { model.format() }.keyboardShortcut("f", modifiers: [.command, .shift])
                Divider()
                Button("Confirmar transacción") { model.finish(commit: true) }
                Button("Revertir transacción") { model.finish(commit: false) }
                Divider()
                Button("Resultados en pestaña") { model.resultsInTab.toggle() }.keyboardShortcut("d")
                Button("Historial…") { model.showHistory = true }.keyboardShortcut("y")
                Divider()
                Button("Plan (EXPLAIN)") { model.launch(.plan) }
                Button("Analizar (EXPLAIN ANALYZE)") { model.launch(.analyze) }
                Button("Consultas favoritas…") { model.showFavorites = true }
                Button("Plantillas de teclado…") { model.showTemplates = true }
                Button("Exportar todo…") { model.launch(.export) }
                Button("Nueva tabla…") { if let conn = model.activeConnection { model.newTable(conn) } }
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
        string: "Administrador de bases de datos PostgreSQL.\nRevisión \(revision())\n\nAplicación hecha por Victor Rommel Zurita.",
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
        alert.messageText = "¿Cerrar SQLManager?"
        let lines = MainActor.assumeIsolated { warnings() }
        alert.informativeText = lines.isEmpty ? "Las consultas escritas se conservan." : lines.joined(separator: "\n")
        alert.addButton(withTitle: "Cerrar")
        alert.addButton(withTitle: "Cancelar").keyEquivalent = "\u{1b}"
        return alert.runModal() == .alertFirstButtonReturn ? .terminateNow : .terminateCancel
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
