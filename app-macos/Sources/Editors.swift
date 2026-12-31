import SwiftUI

/// El código de una función: se comprueba sin guardar y se compila al confirmar.
struct RoutineEditor: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: ObjectWindow
    @State private var confirming = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Button { model.compile(window, commit: false) } label: { Label(L("Comprobar (F9)"), systemImage: "checkmark.circle") }
                Button { confirming = true } label: { Label(L("Compilar"), systemImage: "hammer") }
                Button(L("Deshacer cambios")) { window.code = window.loaded; window.outcome = nil }
                    .disabled(window.code == window.loaded)
                if window.busy { ProgressView().controlSize(.small) }
            }
            .disabled(window.busy)
            SqlEditor(text: $window.code, engine: model.engine, conn: window.conn,
                      onOpen: { model.describe(window.conn, $0) })
            if let outcome = window.outcome {
                ScrollView {
                    Text(outcome.line > 0 ? L("Línea {}: {}", outcome.line, outcome.message) : outcome.message)
                        .foregroundStyle(outcome.ok ? Color.green : Color.red)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(height: 60)
            }
        }
        .confirmationDialog(L("¿Compilar y guardar la función en la base de datos?"), isPresented: $confirming) {
            Button(L("Compilar")) { model.compile(window, commit: true) }
        }
    }
}

/// Propiedades de una secuencia, editables.
struct SequenceForm: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: ObjectWindow

    private func field(_ path: WritableKeyPath<SequenceProps, String>) -> Binding<String> {
        Binding(get: { window.sequence?[keyPath: path] ?? "" }, set: { window.sequence?[keyPath: path] = $0 })
    }

    var body: some View {
        if window.sequence == nil {
            Text(L("Cargando…")).foregroundStyle(.secondary)
        } else {
            ScrollView {
                Form {
                    TextField(L("Esquema"), text: field(\.schema))
                    TextField(L("Nombre"), text: field(\.name))
                    LabeledContent(L("Tipo"), value: window.sequence?.dataType ?? "")
                    TextField(L("Siguiente valor"), text: field(\.next))
                    TextField(L("Valor inicial"), text: field(\.start))
                    TextField(L("Incremento"), text: field(\.increment))
                    TextField(L("Valor mínimo"), text: field(\.min))
                    TextField(L("Valor máximo"), text: field(\.max))
                    TextField(L("Caché"), text: field(\.cache))
                    Toggle(L("Cíclica"), isOn: Binding(
                        get: { window.sequence?.cycle ?? false }, set: { window.sequence?.cycle = $0 }))
                    TextField(L("Propiedad de (esquema.tabla.columna)"), text: field(\.owner))
                        .disabled(window.sequence?.identity ?? false)
                    TextField(L("Comentario"), text: field(\.comment))
                    Button { model.reviewSequence(window) } label: { Label(L("Compilar…"), systemImage: "hammer") }
                        .disabled(window.sequence == window.original)
                }
                .frame(maxWidth: 560)
            }
            .confirmationDialog(L("¿Ejecutar estos cambios?"), isPresented: Binding(
                get: { !window.pending.isEmpty }, set: { if !$0 { window.pending = [] } })) {
                Button(L("Ejecutar")) { model.applySequence(window) }
            } message: {
                Text(window.pending.joined(separator: ";\n"))
            }
        }
    }
}
