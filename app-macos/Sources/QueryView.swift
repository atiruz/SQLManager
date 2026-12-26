import SwiftUI

struct QueryView: View {
    @EnvironmentObject var model: Model
    @ObservedObject var tab: QueryTab

    var body: some View {
        VStack(spacing: 0) {
            // Arriba, las opciones de la ventana.
            HStack {
                if model.resultsInTab {
                    Picker("", selection: $tab.showResults) {
                        Text("Consulta").tag(false)
                        Text("Resultados").tag(true)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                }
                Toggle("Resultados en pestaña", isOn: $model.resultsInTab)
                    .toggleStyle(.button)
                    .help("⌘D")
                Toggle("Conservar resultados", isOn: $model.keepResults)
                    .toggleStyle(.checkbox)
                    .help("Cada ejecución añade resultados en vez de reemplazarlos")
                Spacer()
                if tab.running { ProgressView().controlSize(.small) }
            }
            .padding(.horizontal, 8)
            .padding(.top, 6)
            actions
            if model.resultsInTab {
                if tab.showResults { results } else { editor }
            } else {
                VSplitView {
                    editor
                    results
                }
            }
            Divider()
            // Debajo del editor: las pestañas de consulta y, bajo ellas, los mensajes.
            TabBar()
            Divider()
            // Alto fijo: las pestañas no se mueven al aparecer un mensaje.
            ScrollView {
                Text(tab.messages)
                    .foregroundStyle(tab.failed ? Color.red : Color.secondary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 8)
                    .padding(.top, 4)
            }
            .frame(height: 48)
        }
    }

    private var actions: some View {
        HStack {
            Picker("Ejecutar en", selection: $tab.conn) {
                ForEach(model.profiles.filter { model.connected.contains($0.id) }, id: \.id) {
                    Text($0.name).tag(Int64?.some($0.id))
                }
            }
            .frame(maxWidth: 320)
            Button { model.execute() } label: { Label("Ejecutar", systemImage: "play.fill") }
                .disabled(tab.running)
                .help("Ejecutar todo o lo seleccionado (F9)")
            Button { model.cancel() } label: { Label("Cancelar", systemImage: "stop.fill") }
                .disabled(!tab.running)
            Button("Formatear") { model.format() }
            Button("Plan") { model.launch(.plan) }
                .disabled(tab.running)
                .help("EXPLAIN sin ejecutar")
            Button("Analizar") { model.launch(.analyze) }
                .disabled(tab.running)
                .help("EXPLAIN ANALYZE: ejecuta la sentencia y revierte la transacción (las secuencias sí avanzan)")
            // Si no caben, pasan a un menú.
            ViewThatFits(in: .horizontal) {
                HStack { extras }
                Menu("Más") { extras }.fixedSize()
            }
            Spacer()
        }
        .padding(8)
    }

    @ViewBuilder private var extras: some View {
        Button("Exportar todo…") { model.launch(.export) }
            .disabled(tab.running)
            .help("Todas las filas de la consulta o de lo seleccionado, sin límite")
        Button("Favoritas…") { model.showFavorites = true }
        Button("Plantillas…") { model.showTemplates = true }
            .help("Combinaciones que se expanden con un espacio")
    }

    private var editor: some View {
        SqlEditor(text: $tab.sql, engine: model.engine, conn: tab.conn, onSelection: { tab.selection = $0 },
                  onOpen: { if let id = tab.conn { model.describe(id, $0) } })
            .frame(maxWidth: .infinity, minHeight: 120, maxHeight: .infinity)
    }

    private var results: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let plan = tab.plan {
                HStack {
                    Text("Plan de ejecución").bold()
                    Spacer()
                    Button("Cerrar el plan") { tab.plan = nil }.controlSize(.small)
                }
                PlanView(lines: plan)
            } else if tab.results.count > 1 {
                Picker("Resultado", selection: $tab.shown) {
                    ForEach(tab.results.indices, id: \.self) { Text("\($0 + 1)").tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(maxWidth: 320)
            }
            if tab.plan != nil {
                EmptyView()
            } else if tab.results.indices.contains(tab.shown) {
                ResultView(data: tab.results[tab.shown])
                    .id(tab.results[tab.shown].id)
            } else {
                Text("Escriba una consulta y pulse F9")
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .padding(6)
        .frame(maxWidth: .infinity, minHeight: 120, maxHeight: .infinity)
    }
}
