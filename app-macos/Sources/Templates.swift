import SwiftUI
import AppKit

/// Texto tal cual se escribe: sin comillas tipográficas ni autocorrección.
struct PlainTextView: NSViewRepresentable {
    @Binding var text: String

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        let view = scroll.documentView as! NSTextView
        view.delegate = context.coordinator
        view.isRichText = false
        view.allowsUndo = true
        view.font = .monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.parent = self
        let view = scroll.documentView as! NSTextView
        if view.string != text { view.string = text }
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: PlainTextView
        init(_ parent: PlainTextView) { self.parent = parent }
        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            parent.text = view.string
        }
    }
}

/// Configura las combinaciones que se expanden con un espacio. Nada cambia hasta guardar.
struct TemplatesSheet: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    @State private var draft = TemplateSet(list: [], letters: .asIs)
    @State private var chosen = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Plantillas de autocompletado").font(.headline)
            Text("Escriba la combinación y un espacio en el editor para insertar su texto.")
                .foregroundStyle(.secondary)
            HStack(alignment: .top, spacing: 12) {
                names.frame(width: 170)
                Divider()
                if draft.list.indices.contains(chosen) {
                    form(chosen).id(chosen)
                } else {
                    Spacer()
                }
            }
            .frame(height: 300)
            Picker("El texto se inserta", selection: $draft.letters) {
                Text("tal cual").tag(LetterCase.asIs)
                Text("en MAYÚSCULAS").tag(LetterCase.upper)
                Text("en minúsculas").tag(LetterCase.lower)
            }
            .pickerStyle(.radioGroup)
            .horizontalRadioGroupLayout()
            Divider()
            HStack {
                Button("Restaurar las iniciales") { draft = defaultTemplates(); chosen = 0 }
                    .help("Se aplica al guardar")
                Spacer()
                Button("Cancelar") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Guardar") { save() }
            }
        }
        .padding()
        .frame(width: 660)
        .onAppear {
            do { draft = try model.engine.templates() } catch { model.report(error) }
        }
    }

    private var names: some View {
        VStack(alignment: .leading) {
            List {
                ForEach(draft.list.indices, id: \.self) { i in
                    HStack {
                        Toggle("", isOn: Binding(
                            get: { draft.list.indices.contains(i) && draft.list[i].active },
                            set: { if draft.list.indices.contains(i) { draft.list[i].active = $0 } }))
                            .labelsHidden()
                            .help("Activa")
                        Text(draft.list[i].abbreviation.isEmpty ? "(sin nombre)" : draft.list[i].abbreviation)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                            .onTapGesture { chosen = i }
                    }
                    .listRowBackground(i == chosen ? Color.accentColor.opacity(0.3) : Color.clear)
                }
            }
            HStack {
                Button("+ Nueva") {
                    draft.list.append(TemplateItem(abbreviation: "", expansion: "{cursor}", active: true))
                    chosen = draft.list.count - 1
                }
                Button("Eliminar") {
                    draft.list.remove(at: chosen)
                    chosen = max(0, chosen - 1)
                }
                .disabled(!draft.list.indices.contains(chosen))
            }
        }
    }

    private func form(_ i: Int) -> some View {
        // Al eliminar, la vista anterior aún puede leer un índice que ya no existe.
        let abbreviation = Binding(
            get: { draft.list.indices.contains(i) ? draft.list[i].abbreviation : "" },
            set: { new in
                if draft.list.indices.contains(i) {
                    draft.list[i].abbreviation = new.filter { !$0.isWhitespace && !"(),;".contains($0) }
                }
            })
        let expansion = Binding(
            get: { draft.list.indices.contains(i) ? draft.list[i].expansion : "" },
            set: { if draft.list.indices.contains(i) { draft.list[i].expansion = $0 } })
        return VStack(alignment: .leading) {
            TextField("Combinación", text: abbreviation).frame(width: 240).autocorrectionDisabled()
            HStack {
                Text("Insertar")
                Button("Cursor") { expansion.wrappedValue += "{cursor}" }
                Button("Fecha") { expansion.wrappedValue += "{fecha}" }
                Button("Hora") { expansion.wrappedValue += "{hora}" }
            }
            PlainTextView(text: expansion).border(Color.secondary.opacity(0.3))
        }
    }

    private func save() {
        do {
            try model.engine.saveTemplates(templates: draft)
            model.status = "Plantillas guardadas"
            dismiss()
        } catch { model.report(error) }
    }
}
