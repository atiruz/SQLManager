import SwiftUI
import AppKit
import UniformTypeIdentifiers

/// Un resultado y la fila que se está editando, que se confirma o cancela.
@MainActor
final class GridModel: ObservableObject, Identifiable {
    let id = UUID()
    let conn: Int64
    @Published var grid: ResultGrid
    /// Fila en edición; si `isNew`, es la recién añadida al final.
    @Published var editingRow: Int?
    @Published var isNew = false
    @Published var selected: Int?
    @Published var message = ""
    /// Cambia cada vez que la tabla debe redibujarse.
    @Published var revision = 0
    private(set) var changes: [Int: String?] = [:]
    // Orden, agrupación y totales de lo cargado.
    var sort: (column: Int, ascending: Bool)?
    var groups: [Int] = []
    var totals: [(column: Int, kind: GroupAgg)] = []
    var openGroup = ""
    var groupsDescending = false
    /// Columna de la celda marcada.
    var column: Int?
    private(set) var lines: [GridLine]?
    @Published var summary = ""
    /// Celda abierta en el visor.
    @Published var viewing: ViewedCell?
    weak var table: NSTableView?

    init(conn: Int64, grid: ResultGrid) {
        self.conn = conn
        self.grid = grid
    }

    var cell: ViewedCell? {
        guard let row = selected, let column, row < grid.rows.count else { return nil }
        return ViewedCell(column: column, value: value(row, column))
    }

    var lineCount: Int { lines?.count ?? grid.rows.count }
    func line(_ i: Int) -> GridLine? { lines.map { $0[i] } }
    /// La fila de datos que se ve en la línea `i`.
    func dataRow(_ i: Int) -> Int? {
        guard i >= 0, i < lineCount else { return nil }
        guard let lines else { return i }
        return lines[i].isGroup ? nil : Int(lines[i].row)
    }

    /// Recalcula las líneas; sin orden, grupos ni totales son las filas tal cual.
    func arrangeLines() {
        if sort == nil && groups.isEmpty && totals.isEmpty {
            lines = nil
            summary = ""
        } else {
            let result = arrange(columns: grid.columns, rows: grid.rows, how: Arrangement(
                sortColumn: sort.map { UInt32($0.column) }, sortAscending: sort?.ascending ?? true,
                groups: groups.map { UInt32($0) },
                totals: totals.map { TotalRequest(column: UInt32($0.column), kind: $0.kind) },
                open: openGroup, groupsDescending: groupsDescending))
            lines = result.lines
            summary = result.totals
        }
        revision += 1
    }

    /// Cambia orden, grupos o totales; no con una fila a medias.
    func reshape(_ change: () -> Void) {
        if isEditing {
            message = L("Confirme o cancele la fila en edición")
            return
        }
        change()
        selected = nil
        arrangeLines()
    }

    func toggleGroup(_ line: GridLine) {
        reshape { openGroup = line.open ? line.parent : line.key }
    }

    func reload(_ engine: Engine) {
        guard let row = selected, row < grid.rows.count, editingRow == nil else { return }
        do {
            grid.rows[row] = try engine.reloadRow(id: conn, handle: grid.handle, row: grid.rows[row])
            revision += 1
            message = L("Fila recargada")
        } catch {
            message = Model.text(error)
        }
    }

    var isEditing: Bool { editingRow != nil }
    var canEdit: Bool { !grid.editable.isEmpty }

    func value(_ row: Int, _ column: Int) -> String? {
        if row == editingRow, let changed = changes[column] { return changed }
        return grid.rows[row][column]
    }

    func set(_ row: Int, _ column: Int, _ value: String?) {
        guard column < grid.editable.count, grid.editable[column] else { return }
        if let other = editingRow, other != row {
            message = L("Confirme o cancele la fila en edición")
            revision += 1
            return
        }
        if !isNew && value == grid.rows[row][column] && changes[column] == nil { return }
        editingRow = row
        changes[column] = .some(value)
        revision += 1
    }

    /// ¿Se puede escribir en la celda marcada?
    var canSetNull: Bool {
        guard let row = selected, let column, column < grid.editable.count, grid.editable[column] else { return false }
        return editingRow == nil || editingRow == row
    }

    /// Deja en NULL la celda marcada, y ninguna otra.
    func setNull() {
        // Antes se guarda lo que se estuviera escribiendo.
        table?.window?.makeFirstResponder(table)
        guard canSetNull, let row = selected, let column else { return }
        set(row, column, nil)
    }

    func add() {
        guard canEdit, editingRow == nil else { return }
        // La fila nueva se ve sin agrupar ni ordenar.
        sort = nil
        groups = []
        totals = []
        arrangeLines()
        grid.rows.append(Array(repeating: nil, count: grid.columns.count))
        editingRow = grid.rows.count - 1
        selected = editingRow
        isNew = true
        revision += 1
    }

    func cancel() {
        if isNew { grid.rows.removeLast() }
        finish()
    }

    private func finish() {
        editingRow = nil
        isNew = false
        changes = [:]
        message = ""
        revision += 1
    }

    func confirm(_ engine: Engine) {
        guard let row = editingRow else { return }
        let cells = changes.map { Cell(column: UInt32($0.key), value: $0.value) }
        do {
            let saved = isNew
                ? try engine.insertRow(id: conn, handle: grid.handle, values: cells)
                : try engine.updateRow(id: conn, handle: grid.handle, row: grid.rows[row], changes: cells)
            grid.rows[row] = saved
            finish()
            message = L("Fila guardada")
        } catch {
            message = Model.text(error)
        }
    }

    func delete(_ engine: Engine) {
        guard let row = selected, row < grid.rows.count, editingRow == nil else { return }
        do {
            try engine.deleteRow(id: conn, handle: grid.handle, row: grid.rows[row])
            grid.rows.remove(at: row)
            selected = nil
            arrangeLines()
            message = L("Fila eliminada")
        } catch {
            message = Model.text(error)
        }
    }

    func export(_ engine: Engine) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "resultado.xlsx"
        panel.allowedContentTypes = ["xlsx", "csv", "sql"].compactMap { UTType(filenameExtension: $0) }
        panel.allowsOtherFileTypes = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try engine.export(path: url.path, columns: grid.columns, rows: grid.rows, handle: grid.handle)
            message = L("Exportado a {}", url.lastPathComponent)
        } catch {
            message = Model.text(error)
        }
    }
}

struct ResultView: View {
    @EnvironmentObject var model: Model
    @ObservedObject var data: GridModel
    @State private var confirmingDelete = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                if data.canEdit {
                    Button { data.add() } label: { Label(L("Fila"), systemImage: "plus") }.disabled(data.isEditing)
                    Button { confirmingDelete = true } label: { Label(L("Eliminar"), systemImage: "minus") }
                        .disabled(data.selected == nil || data.isEditing)
                    Button { data.reload(model.engine) } label: { Label(L("Recargar fila"), systemImage: "arrow.clockwise") }
                        .disabled(data.selected == nil || data.isEditing)
                    Button("NULL") { data.setNull() }
                        .disabled(!data.canSetNull)
                        .help(L("Deja en NULL la celda marcada"))
                    if data.isEditing {
                        Button { data.confirm(model.engine) } label: { Label(L("Confirmar fila"), systemImage: "checkmark") }
                            .keyboardShortcut("s")
                        Button { data.cancel() } label: { Label(L("Cancelar"), systemImage: "xmark") }
                    }
                } else if !data.grid.readOnly.isEmpty {
                    Text(L("Solo lectura: {}", data.grid.readOnly)).foregroundStyle(.secondary)
                }
                Button { data.viewing = data.cell } label: { Label(L("Ver celda"), systemImage: "eye") }
                    .disabled(data.cell == nil)
                Text(data.message).foregroundStyle(.secondary).lineLimit(2)
                Spacer()
                Text(L("{} filas", data.grid.rows.count)).foregroundStyle(.secondary)
                Button { data.export(model.engine) } label: { Label(L("Exportar"), systemImage: "square.and.arrow.up") }
            }
            .controlSize(.small)
            GroupBar(data: data)
            ResultTable(data: data, revision: data.revision)
            if !data.summary.isEmpty {
                Text(L("Totales: {}", data.summary)).font(.callout).textSelection(.enabled)
            }
        }
        .confirmationDialog(L("¿Eliminar la fila marcada en la base de datos?"), isPresented: $confirmingDelete) {
            Button(L("Eliminar fila"), role: .destructive) { data.delete(model.engine) }
        }
        .sheet(item: $data.viewing) { CellSheet(title: data.grid.columns[$0.column], value: $0.value) }
    }
}

/// Zona donde se sueltan las cabeceras para agrupar.
struct GroupBar: View {
    @ObservedObject var data: GridModel

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "rectangle.3.group")
            if data.groups.isEmpty {
                Text(L("Arrastre aquí la cabecera de una columna para agrupar")).foregroundStyle(.secondary)
            } else {
                ForEach(data.groups, id: \.self) { column in
                    Button { data.reshape { data.groups.removeAll { $0 == column } } } label: {
                        Label(data.grid.columns[column], systemImage: "xmark")
                    }
                }
                Button { data.reshape { data.groupsDescending.toggle() } } label: {
                    Image(systemName: data.groupsDescending ? "arrow.down" : "arrow.up")
                }
                .help(L("Orden de los grupos"))
            }
            Spacer()
        }
        .font(.callout)
        .controlSize(.small)
        .padding(5)
        .background(Color.secondary.opacity(0.1), in: RoundedRectangle(cornerRadius: 5))
    }
}

/// Cabecera: clic ordena; arrastrar hacia arriba agrupa.
final class GroupingHeader: NSTableHeaderView {
    var onSort: (Int) -> Void = { _ in }
    var onGroup: (Int) -> Void = { _ in }

    override func mouseDown(with event: NSEvent) {
        let start = convert(event.locationInWindow, from: nil)
        let index = column(at: start)
        // Junto al borde se deja a AppKit cambiar el ancho.
        if index < 0 || abs(headerRect(ofColumn: index).maxX - start.x) < 5
            || (index > 0 && abs(headerRect(ofColumn: index).minX - start.x) < 5) {
            super.mouseDown(with: event)
            return
        }
        guard let id = tableView.flatMap({ Int($0.tableColumns[index].identifier.rawValue) }) else { return }
        while let next = window?.nextEvent(matching: [.leftMouseUp, .leftMouseDragged]) {
            let point = convert(next.locationInWindow, from: nil)
            if next.type == .leftMouseDragged {
                NSCursor.closedHand.set()
                continue
            }
            NSCursor.arrow.set()
            // La cabecera usa coordenadas invertidas: arriba es negativo.
            if point.y < -4 { onGroup(id) } else if abs(point.x - start.x) < 5 { onSort(id) }
            return
        }
    }
}

/// Tabla que se recorre con las flechas; un clic solo marca y el doble clic
/// (o Intro) entra a escribir.
final class GridTable: NSTableView {
    var onMove: (_ rows: Int, _ columns: Int) -> Void = { _, _ in }
    var onEdit: () -> Void = {}
    var onContext: (_ row: Int, _ column: Int) -> Void = { _, _ in }

    /// El clic derecho marca la celda sobre la que actuará el menú.
    override func menu(for event: NSEvent) -> NSMenu? {
        let point = convert(event.locationInWindow, from: nil)
        onContext(row(at: point), column(at: point))
        return super.menu(for: event)
    }

    override func validateProposedFirstResponder(_ responder: NSResponder, for event: NSEvent?) -> Bool {
        if responder is NSTextField, event?.type == .leftMouseDown, event?.clickCount == 1 { return false }
        return super.validateProposedFirstResponder(responder, for: event)
    }

    override func keyDown(with event: NSEvent) {
        guard event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty else {
            return super.keyDown(with: event)
        }
        switch event.specialKey {
        case .upArrow: onMove(-1, 0)
        case .downArrow: onMove(1, 0)
        case .leftArrow: onMove(0, -1)
        case .rightArrow: onMove(0, 1)
        case .carriageReturn, .enter: onEdit()
        default: super.keyDown(with: event)
        }
    }
}

/// Rejilla nativa con columnas dinámicas, editable en la misma celda.
struct ResultTable: NSViewRepresentable {
    let data: GridModel
    let revision: Int

    func makeCoordinator() -> Coordinator { Coordinator(data) }

    func makeNSView(context: Context) -> NSScrollView {
        let coordinator = context.coordinator
        let table = GridTable()
        table.onMove = { [weak coordinator] rows, columns in coordinator?.move(rows: rows, columns: columns) }
        table.onEdit = { [weak coordinator] in coordinator?.editMarked() }
        table.onContext = { [weak coordinator] row, column in coordinator?.point(line: row, column: column) }
        table.doubleAction = #selector(Coordinator.doubleClicked(_:))
        data.table = table
        table.usesAlternatingRowBackgroundColors = true
        table.columnAutoresizingStyle = .noColumnAutoresizing
        table.allowsColumnReordering = false
        table.floatsGroupRows = false
        table.dataSource = coordinator
        table.delegate = coordinator
        table.target = coordinator
        table.action = #selector(Coordinator.clicked(_:))
        let header = GroupingHeader()
        header.onGroup = { [data] column in
            data.reshape { if !data.groups.contains(column) { data.groups.append(column) } }
        }
        header.onSort = { [data] column in
            data.reshape {
                if data.sort?.column == column {
                    data.sort = data.sort!.ascending ? (column, false) : nil
                } else {
                    data.sort = (column, true)
                }
            }
        }
        table.headerView = header
        let menu = NSMenu()
        for (title, action) in [(L("Copiar"), #selector(Coordinator.copyCell(_:))), (L("Ver celda"), #selector(Coordinator.viewCell(_:))),
                                (L("Poner NULL"), #selector(Coordinator.setNull(_:)))] {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = coordinator
            menu.addItem(item)
        }
        menu.addItem(.separator())
        let totals = NSMenu()
        for (i, title) in [L("Conteo"), L("Suma"), L("Promedio"), L("Mínimo"), L("Máximo"), L("Quitar totales")].enumerated() {
            let item = NSMenuItem(title: title, action: #selector(Coordinator.total(_:)), keyEquivalent: "")
            item.target = coordinator
            item.tag = i
            totals.addItem(item)
        }
        let parent = NSMenuItem(title: L("Totales de la columna"), action: nil, keyEquivalent: "")
        parent.submenu = totals
        menu.addItem(parent)
        table.menu = menu
        coordinator.table = table
        for (i, name) in data.grid.columns.enumerated() {
            let column = NSTableColumn(identifier: .init("\(i)"))
            column.title = name
            // Ancho según el encabezado y las primeras filas.
            let longest = data.grid.rows.prefix(100).reduce(name.count) { max($0, $1[i]?.count ?? 4) }
            column.width = CGFloat(min(max(longest, 4), 60)) * 7.5 + 12
            table.addTableColumn(column)
        }
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let coordinator = context.coordinator
        if coordinator.revision == revision { return }
        coordinator.revision = revision
        guard let table = coordinator.table else { return }
        // Al redibujar desaparece la celda que tuviera el teclado: se le devuelve a la tabla.
        let focused = (table.window?.firstResponder as? NSView)?.isDescendant(of: table) ?? false
        table.reloadData()
        if focused { table.window?.makeFirstResponder(table) }
    }

    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate {
        let data: GridModel
        var revision = -1
        weak var table: NSTableView?
        init(_ data: GridModel) { self.data = data }

        func numberOfRows(in tableView: NSTableView) -> Int { data.lineCount }

        func tableViewSelectionDidChange(_ notification: Notification) {
            guard let table else { return }
            data.selected = data.dataRow(table.selectedRow)
        }

        /// Clic en una celda: queda marcada junto con toda su fila.
        @objc func clicked(_ table: NSTableView) {
            let line = table.clickedRow
            guard line >= 0, line < data.lineCount else { return }
            if let group = data.line(line), group.isGroup {
                data.toggleGroup(group)
                return
            }
            mark(line: line, column: table.clickedColumn)
        }

        func point(line: Int, column: Int) {
            guard line >= 0, data.dataRow(line) != nil else { return }
            mark(line: line, column: column)
        }

        /// Doble clic en una celda editable: se escribe en ella.
        @objc func doubleClicked(_ table: NSTableView) {
            guard table.clickedRow >= 0, data.dataRow(table.clickedRow) != nil, table.clickedColumn >= 0 else { return }
            mark(line: table.clickedRow, column: table.clickedColumn)
            editMarked()
        }

        private func mark(line: Int, column: Int) {
            guard let table, column >= 0 else { return }
            table.selectRowIndexes([line], byExtendingSelection: false)
            data.selected = data.dataRow(line)
            data.column = Int(table.tableColumns[column].identifier.rawValue)
            data.objectWillChange.send()
            table.enumerateAvailableRowViews { view, row in
                for i in 0..<view.numberOfColumns {
                    guard let cell = view.view(atColumn: i) as? NSView else { continue }
                    outline(cell, row == line && i == column)
                }
            }
        }

        private func outline(_ cell: NSView, _ marked: Bool) {
            cell.wantsLayer = true
            cell.layer?.borderWidth = marked ? 1.5 : 0
            cell.layer?.borderColor = NSColor.controlAccentColor.cgColor
        }

        private var markedColumn: Int? {
            guard let table, let column = data.column else { return nil }
            let found = table.column(withIdentifier: .init("\(column)"))
            return found < 0 ? nil : found
        }

        /// Las filas de grupo se saltan.
        func move(rows: Int, columns: Int) {
            guard let table, data.lineCount > 0, table.numberOfColumns > 0 else { return }
            var line = table.selectedRow
            var next = line < 0 ? 0 : line + rows
            let step = rows < 0 ? -1 : 1
            while next >= 0 && next < data.lineCount && data.dataRow(next) == nil { next += step }
            if next >= 0 && next < data.lineCount { line = next }
            guard line >= 0 else { return }
            let column = min(max((markedColumn ?? 0) + columns, 0), table.numberOfColumns - 1)
            mark(line: line, column: column)
            table.scrollRowToVisible(line)
            table.scrollColumnToVisible(column)
        }

        func editMarked() {
            guard let table, table.selectedRow >= 0, let column = markedColumn,
                  let cell = table.view(atColumn: column, row: table.selectedRow, makeIfNecessary: false) else { return }
            if let field = cell as? NSTextField {
                if field.isEditable { table.window?.makeFirstResponder(field) }
            } else if let box = cell.subviews.first as? NSButton, box.isEnabled {
                box.performClick(nil)
            }
        }

        /// Intro guarda y Esc descarta; en ambos casos vuelven a mandar las flechas.
        func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
            guard let table, let field = control as? NSTextField else { return false }
            if command == #selector(NSResponder.cancelOperation(_:)) {
                field.abortEditing()
            } else if command != #selector(NSResponder.insertNewline(_:)) {
                return false
            }
            table.window?.makeFirstResponder(table)
            return true
        }

        func controlTextDidBeginEditing(_ notification: Notification) {
            guard let table, let field = notification.object as? NSTextField else { return }
            mark(line: table.row(for: field), column: table.column(for: field))
        }

        private func writable(_ column: Int) -> Bool {
            column < data.grid.editable.count && data.grid.editable[column]
        }

        func tableView(_ tableView: NSTableView, isGroupRow row: Int) -> Bool {
            data.line(row)?.isGroup ?? false
        }

        func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row line: Int) -> NSView? {
            let view = content(column, line: line)
            // La marca sigue a la celda aunque se redibuje al desplazarse.
            if let view, let column, let row = data.dataRow(line), row == data.selected,
               Int(column.identifier.rawValue) == data.column {
                outline(view, true)
            }
            return view
        }

        private func content(_ column: NSTableColumn?, line: Int) -> NSView? {
            if let group = data.line(line), group.isGroup {
                let indent = String(repeating: "      ", count: Int(group.depth))
                let name = data.grid.columns[Int(group.column)]
                let totals = group.totals.isEmpty ? "" : "   —   \(group.totals)"
                let title = "\(indent)\(group.open ? "▾" : "▸")  \(name): \(group.value ?? "NULL")  (\(group.count))\(totals)"
                let button = NSButton(title: title, target: self, action: #selector(openGroup(_:)))
                button.isBordered = false
                button.alignment = .left
                button.tag = line
                return button
            }
            guard let column, let i = Int(column.identifier.rawValue), let row = data.dataRow(line),
                  row < data.grid.rows.count else { return nil }
            let value = data.value(row, i)
            let kind = data.grid.kinds[i]
            if kind == .bool {
                // Casilla de tres estados (verdadero, falso o NULL), centrada.
                let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(toggle(_:)))
                box.allowsMixedState = true
                box.state = value == "t" ? .on : (value == "f" ? .off : .mixed)
                box.isEnabled = writable(i)
                box.identifier = column.identifier
                box.translatesAutoresizingMaskIntoConstraints = false
                let holder = NSView()
                holder.addSubview(box)
                NSLayoutConstraint.activate([
                    box.centerXAnchor.constraint(equalTo: holder.centerXAnchor),
                    box.centerYAnchor.constraint(equalTo: holder.centerYAnchor),
                ])
                return holder
            }
            let shown = value.map { $0.count > 500 ? String($0.prefix(500)) : $0 }
            let field = NSTextField(string: shown ?? "")
            field.placeholderString = value == nil ? "NULL" : nil
            field.isBordered = false
            // Solo se colorea lo modificado, no la fila entera.
            field.drawsBackground = data.editingRow == row && data.changes[i] != nil
            field.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.35)
            // Un valor recortado solo se ve entero en «Ver celda».
            field.isEditable = writable(i) && (value?.count ?? 0) <= 500
            field.isSelectable = true
            field.lineBreakMode = .byTruncatingTail
            field.usesSingleLineMode = true
            field.identifier = column.identifier
            field.delegate = self
            field.alignment = kind == .number ? .right : .left
            field.toolTip = shown
            return field
        }

        @objc func openGroup(_ sender: NSButton) {
            if let group = data.line(sender.tag) { data.toggleGroup(group) }
        }

        func controlTextDidEndEditing(_ notification: Notification) {
            guard let table, let field = notification.object as? NSTextField,
                  let column = field.identifier.flatMap({ Int($0.rawValue) }),
                  let row = data.dataRow(table.row(for: field)) else { return }
            // Un NULL que se deja vacío sigue siendo NULL.
            if field.stringValue.isEmpty && data.value(row, column) == nil { return }
            data.set(row, column, field.stringValue)
        }

        @objc func toggle(_ box: NSButton) {
            guard let table, let column = box.identifier.flatMap({ Int($0.rawValue) }),
                  let row = data.dataRow(table.row(for: box)) else { return }
            data.set(row, column, data.value(row, column) == "t" ? "f" : "t")
        }

        private var pointed: (row: Int, column: Int)? {
            guard let table, table.clickedColumn >= 0, let row = data.dataRow(table.clickedRow),
                  let column = Int(table.tableColumns[table.clickedColumn].identifier.rawValue) else { return nil }
            return (row, column)
        }

        @objc func setNull(_ sender: NSMenuItem) {
            if let p = pointed { data.set(p.row, p.column, nil) }
        }

        @objc func viewCell(_ sender: NSMenuItem) {
            if let p = pointed { data.viewing = ViewedCell(column: p.column, value: data.value(p.row, p.column)) }
        }

        @objc func copyCell(_ sender: NSMenuItem) {
            guard let p = pointed else { return }
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(data.value(p.row, p.column) ?? "", forType: .string)
        }

        @objc func total(_ sender: NSMenuItem) {
            guard let table, table.clickedColumn >= 0,
                  let column = Int(table.tableColumns[table.clickedColumn].identifier.rawValue) else { return }
            let kinds: [GroupAgg] = [.count, .sum, .avg, .min, .max]
            data.reshape {
                if sender.tag < kinds.count {
                    data.totals.removeAll { $0.column == column && $0.kind == kinds[sender.tag] }
                    data.totals.append((column, kinds[sender.tag]))
                } else {
                    data.totals.removeAll { $0.column == column }
                }
            }
        }
    }
}
