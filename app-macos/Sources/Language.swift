import Foundation

/// El texto en el idioma elegido, con cada dato en el siguiente `{}`.
func L(_ spanish: String, _ values: Any...) -> String {
    let parts = translate(text: spanish).components(separatedBy: "{}")
    return parts.dropFirst().enumerated().reduce(parts[0]) { text, part in
        text + (part.offset < values.count ? String(describing: values[part.offset]) : "") + part.element
    }
}

/// La preferencia guardada: `es`, `en` o vacía para la del sistema.
enum LanguageChoice {
    static var saved: String { UserDefaults.standard.string(forKey: "language") ?? "" }

    static func apply() {
        _ = useLanguage(choice: saved, system: Locale.preferredLanguages.first ?? "")
    }

    /// `AppleLanguages` hace que los menús y diálogos de macOS sigan la elección.
    static func save(_ choice: String) {
        UserDefaults.standard.set(choice, forKey: "language")
        if choice.isEmpty {
            UserDefaults.standard.removeObject(forKey: "AppleLanguages")
        } else {
            UserDefaults.standard.set([choice], forKey: "AppleLanguages")
        }
    }
}
