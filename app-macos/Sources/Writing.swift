import SwiftUI

/// Lo que se quiere hacer con una consulta.
enum QueryAction {
    case run, plan, analyze, export
}

/// Una consulta que espera los valores de sus `:parámetros`.
struct ParamRequest: Identifiable {
    let id = UUID()
    let tab: QueryTab.ID
    let action: QueryAction
    let sql: String
    let names: [String]
}

struct ParamSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    let request: ParamRequest
    @State private var values: [ParamValue] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(L("Parámetros de la consulta")).font(.headline)
            ForEach($values, id: \.name) { $value in
                HStack {
                    Text(value.name).frame(width: 110, alignment: .trailing)
                    TextField("", text: $value.text).labelsHidden().disabled(value.null)
                    Toggle("NULL", isOn: $value.null)
                    Toggle(L("sin comillas"), isOn: $value.raw)
                        .help(L("Se inserta tal cual; por ejemplo para una lista o un nombre de columna"))
                }
            }
            HStack {
                Spacer()
                Button(L("Cancelar")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(L("Ejecutar")) {
                    dismiss()
                    model.answer(request, values)
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding()
        .frame(width: 560)
        .onAppear {
            values = request.names.map { model.paramValues[$0] ?? ParamValue(name: $0, text: "", null: false, raw: false) }
        }
    }
}

/// El plan de ejecución, con sus avisos.
struct PlanView: View {
    let lines: [PlanStep]

    var body: some View {
        ScrollView([.horizontal, .vertical]) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(lines.indices, id: \.self) { i in
                    let line = lines[i]
                    let indent = String(repeating: "    ", count: Int(line.depth))
                    Text(indent + line.text)
                    ForEach(line.warnings, id: \.self) { warning in
                        Text("\(indent)    ⚠ \(warning)").foregroundStyle(.orange)
                    }
                }
            }
            .font(.system(.body, design: .monospaced))
            .textSelection(.enabled)
            .padding(6)
        }
        .defaultScrollAnchor(.topLeading)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

/// Consultas guardadas con nombre.
struct FavoritesSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    @State private var list: [Favorite] = []
    @State private var name = ""
    @State private var filter = ""

    private var shown: [Favorite] {
        list.filter {
            filter.isEmpty || $0.name.localizedCaseInsensitiveContains(filter) || $0.sql.localizedCaseInsensitiveContains(filter)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(L("Consultas favoritas")).font(.headline)
            HStack {
                TextField(L("Nombre"), text: $name)
                Button(L("Guardar la consulta actual")) { save() }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || model.currentText.isEmpty)
                    .help(L("La selección o, si no hay, toda la pestaña"))
            }
            Divider()
            TextField(L("Filtrar"), text: $filter)
            List(shown, id: \.name) { favorite in
                HStack {
                    Button(L("Abrir")) {
                        model.openOffline(favorite.sql, title: favorite.name)
                        dismiss()
                    }
                    Button(L("Eliminar")) { delete(favorite) }
                    Text(favorite.name)
                    Text(favorite.sql.replacingOccurrences(of: "\n", with: " "))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                .help(favorite.sql)
            }
            if list.isEmpty { Text(L("Aún no hay favoritas.")).foregroundStyle(.secondary) }
            HStack {
                Spacer()
                Button(L("Cerrar")) { dismiss() }.keyboardShortcut(.cancelAction)
            }
        }
        .padding()
        .frame(width: 620, height: 440)
        .onAppear { load { try model.engine.favorites() } }
    }

    private func load(_ read: () throws -> [Favorite]) {
        do { list = try read() } catch { model.report(error) }
    }

    private func save() {
        load { try model.engine.saveFavorite(name: name.trimmingCharacters(in: .whitespaces), text: model.currentText) }
        name = ""
    }

    private func delete(_ favorite: Favorite) {
        load { try model.engine.deleteFavorite(name: favorite.name) }
    }
}
