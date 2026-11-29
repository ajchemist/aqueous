// Quick Look of what an .aqr archive holds (the app's extension, AqueousPreview.appex): its tree
// of crates/aqr-ql, linked in as the sandbox hides the app's own aqr, in an outline view, which
// draws the rows it shows alone. Its texts are aqr-l10n's, by aqr-ql.
import Cocoa
import QuickLookUI
import UniformTypeIdentifiers

final class Node {
    let id: UInt32
    init(_ id: UInt32) { self.id = id }
}

@objc(PreviewViewController)
final class PreviewViewController: NSViewController, QLPreviewingController, NSOutlineViewDataSource, NSOutlineViewDelegate {
    private var listing: OpaquePointer?
    private var nodes: [Node?] = []
    private var sized = false
    private let outline = NSOutlineView()
    private let heading = NSTextField(labelWithString: "")
    private let summary = NSTextField(wrappingLabelWithString: "")
    private var icons: [String: NSImage] = [:]
    private let dates: DateFormatter = {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("yMMddHHmm")
        return f
    }()

    deinit { if let l = listing { aqr_ql_close(l) } }

    override func loadView() {
        let v = NSView(frame: NSRect(x: 0, y: 0, width: 860, height: 640))
        heading.font = .boldSystemFont(ofSize: 15)
        heading.lineBreakMode = .byTruncatingMiddle
        summary.font = .systemFont(ofSize: 12)
        summary.textColor = .secondaryLabelColor
        aqr_ql_init(Locale.preferredLanguages.joined(separator: "\n"))
        for (i, (id, width, right)) in [("name", 420.0, false), ("items", 90.0, true), ("size", 90.0, true), ("date", 150.0, false)].enumerated() {
            let c = NSTableColumn(identifier: .init(id))
            c.title = take(aqr_ql_column(UInt8(i))); c.width = width; c.minWidth = 60
            if right { c.headerCell.alignment = .right }
            outline.addTableColumn(c)
        }
        outline.outlineTableColumn = outline.tableColumns[0]
        outline.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        outline.usesAlternatingRowBackgroundColors = true
        outline.style = .fullWidth
        outline.autosaveExpandedItems = false
        outline.dataSource = self
        outline.delegate = self
        let scroll = NSScrollView()
        scroll.documentView = outline
        scroll.hasVerticalScroller = true
        scroll.borderType = .noBorder
        let stack = NSStackView(views: [heading, summary])
        stack.orientation = .vertical; stack.alignment = .leading; stack.spacing = 4
        for s in [stack, scroll] as [NSView] { s.translatesAutoresizingMaskIntoConstraints = false; v.addSubview(s) }
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: v.topAnchor, constant: 14),
            stack.leadingAnchor.constraint(equalTo: v.leadingAnchor, constant: 16),
            stack.trailingAnchor.constraint(equalTo: v.trailingAnchor, constant: -16),
            scroll.topAnchor.constraint(equalTo: stack.bottomAnchor, constant: 10),
            scroll.leadingAnchor.constraint(equalTo: v.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: v.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: v.bottomAnchor),
        ])
        view = v
        preferredContentSize = v.frame.size
    }

    // (the completion handler's form, not async: Swift's concurrency is not in macOS 11, and the
    // extension carries no runtime of it)
    func preparePreviewOfFile(at url: URL, completionHandler handler: @escaping (Error?) -> Void) {
        let rv = try? url.resourceValues(forKeys: [.fileSizeKey, .volumeIsLocalKey])
        // The sizes read the files' formula blocks too: of a local volume alone (a remote one
        // reads them slowly), the tree of the metadata blocks being quick anywhere.
        let local = rv?.volumeIsLocal ?? true
        DispatchQueue.global(qos: .userInitiated).async {
            let l = url.path.withCString { aqr_ql_open($0, local) }!
            DispatchQueue.main.async {
                self.show(l, name: url.lastPathComponent, fileSize: Int64(rv?.fileSize ?? 0))
                handler(nil)
            }
        }
    }

    func show(_ l: OpaquePointer, name: String, fileSize: Int64) {
        listing = l
        heading.stringValue = name
        summary.stringValue = take(aqr_ql_summary(l, UInt64(max(fileSize, 0))))
        if aqr_ql_encrypted(l) || aqr_ql_error(l) != nil {
            if aqr_ql_error(l) != nil { summary.textColor = .systemRed }
            return
        }
        sized = aqr_ql_sized(l)
        // the sizes not read (of a remote volume): no column of them
        outline.tableColumn(withIdentifier: .init("size"))?.isHidden = !sized
        var t = [UInt64](repeating: 0, count: 3)
        aqr_ql_totals(l, &t)
        nodes = Array(repeating: nil, count: Int(t[0] + t[1] + t[2]) + 1 + 64)
        outline.reloadData()
        // one folder at the top, as of a single directory archived: open it
        let top = kids(0)
        if top.count == 1, entry(top[0]).kind == 0 { outline.expandItem(node(top[0])) }
    }

    func entry(_ i: UInt32) -> AqrQlEntry { aqr_ql_entry(listing!, i)!.pointee }

    func kids(_ i: UInt32) -> UnsafeBufferPointer<UInt32> {
        var n = 0
        let p = aqr_ql_children(listing!, i, &n)
        return UnsafeBufferPointer(start: p, count: n)
    }

    func node(_ i: UInt32) -> Node {
        let k = Int(i)
        if k >= nodes.count { nodes += Array(repeating: nil, count: k - nodes.count + 1) }
        if let n = nodes[k] { return n }
        let n = Node(i); nodes[k] = n
        return n
    }

    func id(_ item: Any?) -> UInt32 { (item as? Node)?.id ?? 0 }

    func outlineView(_ o: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
        listing == nil || aqr_ql_error(listing!) != nil ? 0 : kids(id(item)).count
    }

    func outlineView(_ o: NSOutlineView, child index: Int, ofItem item: Any?) -> Any { node(kids(id(item))[index]) }

    func outlineView(_ o: NSOutlineView, isItemExpandable item: Any) -> Bool { !kids(id(item)).isEmpty }

    func outlineView(_ o: NSOutlineView, viewFor column: NSTableColumn?, item: Any) -> NSView? {
        guard let column else { return nil }
        let e = entry(id(item))
        let cell = o.makeView(withIdentifier: column.identifier, owner: self) as? NSTableCellView ?? makeCell(column.identifier)
        let text: String
        switch column.identifier.rawValue {
        case "name":
            let name = String(cString: e.name)
            text = e.target.map { "\(name) → \(String(cString: $0))" } ?? name
            cell.imageView?.image = icon(e, name)
        case "items":
            text = e.kind == 0 ? take(aqr_ql_items(e.files)) : ""
        case "size":
            text = e.kind <= 1 ? take(aqr_ql_size(e.size)) : ""
        default:
            text = e.has_mtime ? dates.string(from: Date(timeIntervalSince1970: TimeInterval(e.mtime))) : ""
        }
        cell.textField?.stringValue = text
        return cell
    }

    func makeCell(_ id: NSUserInterfaceItemIdentifier) -> NSTableCellView {
        let cell = NSTableCellView()
        cell.identifier = id
        let tf = NSTextField(labelWithString: "")
        tf.lineBreakMode = id.rawValue == "name" ? .byTruncatingMiddle : .byTruncatingTail
        tf.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(tf); cell.textField = tf
        var cs = [tf.centerYAnchor.constraint(equalTo: cell.centerYAnchor), tf.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -4)]
        if id.rawValue == "name" {
            let iv = NSImageView()
            iv.translatesAutoresizingMaskIntoConstraints = false
            cell.addSubview(iv); cell.imageView = iv
            cs += [iv.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 2), iv.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
                   iv.widthAnchor.constraint(equalToConstant: 16), iv.heightAnchor.constraint(equalToConstant: 16),
                   tf.leadingAnchor.constraint(equalTo: iv.trailingAnchor, constant: 5)]
        } else {
            tf.alignment = id.rawValue == "date" ? .left : .right
            tf.textColor = .secondaryLabelColor
            tf.font = .monospacedDigitSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
            cs.append(tf.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 4))
        }
        NSLayoutConstraint.activate(cs)
        return cell
    }

    func icon(_ e: AqrQlEntry, _ name: String) -> NSImage {
        let key = e.kind == 0 ? "/" : e.kind == 2 ? "@" : (name as NSString).pathExtension.lowercased()
        if let i = icons[key] { return i }
        let type: UTType = e.kind == 0 ? .folder : e.kind == 2 ? .aliasFile : UTType(filenameExtension: key) ?? .data
        let i = NSWorkspace.shared.icon(for: type)
        icons[key] = i
        return i
    }

    /// A text of aqr-ql's, freed.
    func take(_ p: UnsafeMutablePointer<CChar>?) -> String {
        guard let p else { return "" }
        defer { aqr_ql_free(p) }
        return String(cString: p)
    }
}
