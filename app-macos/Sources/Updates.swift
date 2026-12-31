import AppKit

/// Aviso de versión nueva, su instalación y el reinicio.
@MainActor
enum Updates {
    private static var busy = false
    /// La versión recién instalada, que se abre al salir.
    static var pending: String?

    /// Con `asked` se informa también si no hay nada nuevo o no hay internet.
    static func check(_ model: Model, asked: Bool) {
        if busy { return }
        busy = true
        Task.detached {
            let found = Result { try checkUpdate() }
            await MainActor.run {
                busy = false
                switch found {
                case let .success(update?): offer(update, model)
                case .success(nil): if asked { tell(L("Ya tiene la última versión ({}).", current()), "") }
                case let .failure(error): if asked { tell(L("No se pudo consultar la última versión"), Model.text(error)) }
                }
            }
        }
    }

    private static func current() -> String {
        Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
    }

    private static func tell(_ title: String, _ detail: String) {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        alert.runModal()
    }

    private static func offer(_ update: Update, _ model: Model) {
        let alert = NSAlert()
        alert.messageText = L("Hay una versión nueva: {} (tiene la {}).", update.version, current())
        alert.informativeText = L("Se descargan {} MB y se reemplaza esta aplicación.", (update.size + 999_999) / 1_000_000)
        alert.addButton(withTitle: L("Descargar e instalar"))
        alert.addButton(withTitle: L("Más tarde")).keyEquivalent = "\u{1b}"
        alert.addButton(withTitle: L("Ver en GitHub"))
        switch alert.runModal() {
        case .alertFirstButtonReturn: install(update, model)
        case .alertThirdButtonReturn: if let page = URL(string: update.page) { NSWorkspace.shared.open(page) }
        default: break
        }
    }

    private static func install(_ update: Update, _ model: Model) {
        busy = true
        model.status = L("Descargando la versión {}…", update.version)
        Task.detached {
            let done = Result { try installUpdate(update: update) }
            await MainActor.run {
                busy = false
                switch done {
                case let .success(target):
                    model.status = L("La versión {} quedó instalada.", update.version)
                    let alert = NSAlert()
                    alert.messageText = model.status
                    alert.addButton(withTitle: L("Reiniciar ahora"))
                    alert.addButton(withTitle: L("Más tarde")).keyEquivalent = "\u{1b}"
                    if alert.runModal() == .alertFirstButtonReturn {
                        // Pasa por la confirmación de salida; si se cancela, no se reinicia.
                        pending = target
                        NSApp.terminate(nil)
                    }
                case let .failure(error):
                    model.status = ""
                    tell(L("No se pudo actualizar"), Model.text(error))
                }
            }
        }
    }
}
