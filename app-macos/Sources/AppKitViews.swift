import SwiftUI
import AppKit

/// NSTextView que ofrece las columnas y objetos que sugiere el núcleo.
final class SqlTextView: NSTextView {
    var engine: Engine?
    var conn: Int64?
    /// `true` al pedir la lista de objetos con Ctrl+Espacio.
    private var listing = false
    private var suggestions: Suggestions?
    var onOpen: (Object) -> Void = { _ in }
    /// Objetos nombrados en el texto, subrayados.
    private var references: [ObjectReference] = []

    /// ⌘+clic sobre un objeto subrayado lo abre.
    override func mouseDown(with event: NSEvent) {
        if event.modifierFlags.contains(.command) {
            let index = characterIndexForInsertion(at: convert(event.locationInWindow, from: nil))
            if let found = references.first(where: { index >= Int($0.start) && index < Int($0.start + $0.length) }) {
                onOpen(found.object)
                return
            }
        }
        super.mouseDown(with: event)
    }

    override func keyDown(with event: NSEvent) {
        if event.modifierFlags.contains(.control) && event.charactersIgnoringModifiers == " " {
            listing = true
            complete(nil)
            return
        }
        if moveInLine(event) { return }
        super.keyDown(with: event)
    }

    /// Inicio y Fin van a los extremos de la línea (con Mayúsculas, seleccionando);
    /// con ⌘ o Ctrl, a los del texto. Por sí solo macOS solo desplaza la vista.
    private func moveInLine(_ event: NSEvent) -> Bool {
        guard let key = event.specialKey, key == .home || key == .end, !event.modifierFlags.contains(.option) else {
            return false
        }
        let home = key == .home
        let select = event.modifierFlags.contains(.shift)
        if !event.modifierFlags.isDisjoint(with: [.command, .control]) {
            switch (home, select) {
            case (true, false): moveToBeginningOfDocument(nil)
            case (true, true): moveToBeginningOfDocumentAndModifySelection(nil)
            case (false, false): moveToEndOfDocument(nil)
            case (false, true): moveToEndOfDocumentAndModifySelection(nil)
            }
        } else {
            switch (home, select) {
            case (true, false): moveToLeftEndOfLine(nil)
            case (true, true): moveToLeftEndOfLineAndModifySelection(nil)
            case (false, false): moveToRightEndOfLine(nil)
            case (false, true): moveToRightEndOfLineAndModifySelection(nil)
            }
        }
        scrollRangeToVisible(selectedRange())
        return true
    }

    private var halves: (before: String, after: String) {
        let text = string as NSString
        let cursor = selectedRange().location
        return (text.substring(to: cursor), text.substring(from: cursor))
    }

    /// Tras un punto ofrece columnas; tras un espacio aplica las plantillas.
    func typed(_ last: String) {
        guard let engine else { return }
        if last == "." {
            listing = false
            complete(nil)
        } else if last == " " {
            let (before, after) = halves
            guard let change = engine.expand(before: before, after: after) else { return }
            let cursor = selectedRange().location
            let removed = (String(before.suffix(Int(change.remove))) as NSString).length
            insertText(change.insert, replacementRange: NSRange(location: cursor - removed, length: removed))
            let back = (String(change.insert.suffix(Int(change.back))) as NSString).length
            setSelectedRange(NSRange(location: selectedRange().location - back, length: 0))
        }
    }

    override var rangeForUserCompletion: NSRange {
        let cursor = selectedRange().location
        let (before, after) = halves
        guard let engine, let conn,
              let found = engine.complete(id: conn, before: before, after: after, list: listing)
        else { return NSRange(location: NSNotFound, length: 0) }
        suggestions = found
        let length = (found.prefix as NSString).length
        return NSRange(location: cursor - length, length: length)
    }

    override func completions(forPartialWordRange charRange: NSRange, indexOfSelectedItem index: UnsafeMutablePointer<Int>) -> [String]? {
        index.pointee = 0
        return suggestions?.items.map(\.label)
    }

    override func insertCompletion(_ word: String, forPartialWordRange charRange: NSRange, movement: Int, isFinal flag: Bool) {
        let item = suggestions?.items.first { $0.label == word }
        super.insertCompletion(item?.insert ?? word, forPartialWordRange: charRange, movement: movement, isFinal: flag)
        if flag, let item, item.back > 0, movement != NSTextMovement.cancel.rawValue {
            setSelectedRange(NSRange(location: selectedRange().location - Int(item.back), length: 0))
        }
    }

    func paint() {
        guard let storage = textStorage else { return }
        let full = NSRange(location: 0, length: storage.length)
        storage.beginEditing()
        storage.addAttribute(.foregroundColor, value: NSColor.textColor, range: full)
        for span in highlightSql(text: string) {
            storage.addAttribute(.foregroundColor, value: span.color.nsColor, range: NSRange(location: Int(span.start), length: Int(span.length)))
        }
        storage.removeAttribute(.underlineStyle, range: full)
        references = conn.flatMap { id in engine?.references(id: id, text: string) } ?? []
        for found in references {
            let range = NSRange(location: Int(found.start), length: Int(found.length))
            if NSMaxRange(range) <= storage.length {
                storage.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: range)
            }
        }
        storage.endEditing()
    }
}

/// Números de línea a la izquierda del editor.
final class LineRuler: NSRulerView {
    init(_ view: NSTextView, scroll: NSScrollView) {
        super.init(scrollView: scroll, orientation: .verticalRuler)
        clientView = view
        ruleThickness = 40
        clipsToBounds = true
    }

    required init(coder: NSCoder) { fatalError("no se usa") }

    override func drawHashMarksAndLabels(in rect: NSRect) {
        guard let view = clientView as? NSTextView, let layout = view.layoutManager else { return }
        NSColor.controlBackgroundColor.setFill()
        rect.fill()
        let text = view.string as NSString
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .regular),
            .foregroundColor: NSColor.secondaryLabelColor,
        ]
        let shift = convert(NSPoint.zero, from: view).y + view.textContainerInset.height
        func draw(_ number: Int, _ y: CGFloat) {
            let label = "\(number)" as NSString
            let width = label.size(withAttributes: attributes).width
            label.draw(at: NSPoint(x: ruleThickness - width - 5, y: y + shift + 1), withAttributes: attributes)
        }
        var number = 1
        var index = 0
        while index < text.length {
            let line = text.lineRange(for: NSRange(location: index, length: 0))
            let glyph = layout.glyphIndexForCharacter(at: index)
            draw(number, layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minY)
            index = NSMaxRange(line)
            number += 1
        }
        // La línea vacía tras un salto final, o el texto vacío.
        if text.length == 0 || text.hasSuffix("\n") { draw(number, layout.extraLineFragmentRect.minY) }
    }
}

/// Editor SQL coloreado que informa de la selección.
struct SqlEditor: NSViewRepresentable {
    @Binding var text: String
    var engine: Engine?
    var conn: Int64?
    var editable = true
    var onSelection: (String) -> Void = { _ in }
    var onOpen: (Object) -> Void = { _ in }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView {
        let view = SqlTextView(frame: .zero)
        view.delegate = context.coordinator
        view.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        view.isRichText = false
        view.isEditable = editable
        view.allowsUndo = true
        view.usesFindBar = true
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.isVerticallyResizable = true
        view.autoresizingMask = [.width]
        view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        view.textContainer?.widthTracksTextView = true
        view.string = text
        view.engine = engine
        view.conn = conn
        view.onOpen = onOpen
        view.paint()
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.documentView = view
        scroll.verticalRulerView = LineRuler(view, scroll: scroll)
        scroll.hasVerticalRuler = true
        scroll.rulersVisible = true
        scroll.contentView.postsBoundsChangedNotifications = true
        context.coordinator.observe(scroll)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.parent = self
        let view = scroll.documentView as! SqlTextView
        let changed = view.conn != conn
        view.engine = engine
        view.conn = conn
        view.onOpen = onOpen
        if view.string != text || changed {
            view.string = text
            view.paint()
        }
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: SqlEditor
        private var last = ""
        init(_ parent: SqlEditor) { self.parent = parent }

        /// Los números acompañan al desplazamiento.
        func observe(_ scroll: NSScrollView) {
            NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: scroll.contentView, queue: .main) { [weak scroll] _ in
                MainActor.assumeIsolated { scroll?.verticalRulerView?.needsDisplay = true }
            }
        }

        func textView(_ view: NSTextView, shouldChangeTextIn range: NSRange, replacementString: String?) -> Bool {
            last = replacementString ?? ""
            return true
        }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? SqlTextView else { return }
            parent.text = view.string
            view.paint()
            view.enclosingScrollView?.verticalRulerView?.needsDisplay = true
            let typed = last
            last = ""
            if typed == "." || typed == " " {
                DispatchQueue.main.async { view.typed(typed) }
            }
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            parent.onSelection((view.string as NSString).substring(with: view.selectedRange()))
        }
    }
}

extension SqlColor {
    var nsColor: NSColor {
        switch self {
        case .plain: .textColor
        case .keyword: .systemBlue
        case .type: .systemTeal
        case .function: .systemBrown
        case .operator: .systemPink
        case .str: .systemOrange
        case .number: .systemGreen
        case .comment: .systemGray
        }
    }
}
