import SwiftUI

/// El código de una función: se comprueba sin guardar y se compila al confirmar.
struct RoutineEditor: View {
    @EnvironmentObject var model: Model
    @ObservedObject var window: ObjectWindow
    @State private var confirming = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Button { model.compile(window, commit: false) } label: { Label("Comprobar (F9)", systemImage: "checkmark.circle") }
                Button { confirming = true } label: { Label("Compilar", systemImage: "hammer") }
                Button("Deshacer cambios") { window.code = window.loaded; window.outcome = nil }
                    .disabled(window.code == window.loaded)
                if window.busy { ProgressView().controlSize(.small) }
            }
            .disabled(window.busy)
            SqlEditor(text: $window.code, engine: model.engine, conn: window.conn,
                      onOpen: { model.describe(window.conn, $0) })
            if let outcome = window.outcome {
                ScrollView {
                    Text(outcome.line > 0 ? "Línea \(outcome.line): \(outcome.message)" : outcome.message)
                        .foregroundStyle(outcome.ok ? Color.green : Color.red)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(height: 60)
            }
        }
        .confirmationDialog("¿Compilar y guardar la función en la base de datos?", isPresented: $confirming) {
            Button("Compilar") { model.compile(window, commit: true) }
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
            Text("Cargando…").foregroundStyle(.secondary)
        } else {
            ScrollView {
                Form {
                    TextField("Esquema", text: field(\.schema))
                    TextField("Nombre", text: field(\.name))
                    LabeledContent("Tipo", value: window.sequence?.dataType ?? "")
                    TextField("Siguiente valor", text: field(\.next))
                    TextField("Valor inicial", text: field(\.start))
                    TextField("Incremento", text: field(\.increment))
                    TextField("Valor mínimo", text: field(\.min))
                    TextField("Valor máximo", text: field(\.max))
                    TextField("Caché", text: field(\.cache))
                    Toggle("Cíclica", isOn: Binding(
                        get: { window.sequence?.cycle ?? false }, set: { window.sequence?.cycle = $0 }))
                    TextField("Propiedad de (esquema.tabla.columna)", text: field(\.owner))
                        .disabled(window.sequence?.identity ?? false)
                    TextField("Comentario", text: field(\.comment))
                    Button { model.reviewSequence(window) } label: { Label("Compilar…", systemImage: "hammer") }
                        .disabled(window.sequence == window.original)
                }
                .frame(maxWidth: 560)
            }
            .confirmationDialog("¿Ejecutar estos cambios?", isPresented: Binding(
                get: { !window.pending.isEmpty }, set: { if !$0 { window.pending = [] } })) {
                Button("Ejecutar") { model.applySequence(window) }
            } message: {
                Text(window.pending.joined(separator: ";\n"))
            }
        }
    }
}
