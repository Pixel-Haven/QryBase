import AppKit
import QryBaseKit
import SwiftUI

private final class LineNumberRulerView: NSRulerView {
    weak var textView: NSTextView?
    var isDarkMode: Bool = true { didSet { needsDisplay = true } }
    var bgHex: UInt32 = 0x1E1E1E { didSet { needsDisplay = true } }

    init(scrollView: NSScrollView, textView: NSTextView) {
        self.textView = textView
        super.init(scrollView: scrollView, orientation: .verticalRuler)
        self.clientView = textView
        self.ruleThickness = 36
    }

    @available(*, unavailable)
    required init(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func drawHashMarksAndLabels(in rect: NSRect) {
        let bgColor = NSColor(
            srgbRed: CGFloat((bgHex >> 16) & 0xFF) / 255.0,
            green: CGFloat((bgHex >> 8) & 0xFF) / 255.0,
            blue: CGFloat(bgHex & 0xFF) / 255.0,
            alpha: 1.0
        )
        bgColor.setFill()
        rect.fill()

        // 1px pure-neutral vertical divider along right edge of gutter
        let dividerColor = isDarkMode
            ? NSColor(srgbRed: 0x33 / 255.0, green: 0x33 / 255.0, blue: 0x33 / 255.0, alpha: 1.0)
            : NSColor(srgbRed: 0xDC / 255.0, green: 0xDC / 255.0, blue: 0xDC / 255.0, alpha: 1.0)
        dividerColor.setFill()
        NSRect(x: bounds.width - 1, y: rect.minY, width: 1, height: rect.height).fill()

        guard let textView,
              let layoutManager = textView.layoutManager,
              let textContainer = textView.textContainer else { return }

        let visibleRect = scrollView?.contentView.bounds ?? textView.visibleRect
        let text = textView.string as NSString
        let insetY = textView.textContainerInset.height
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedSystemFont(ofSize: 11, weight: .regular),
            .foregroundColor: isDarkMode
                ? NSColor(srgbRed: 0x8E / 255.0, green: 0x8E / 255.0, blue: 0x8E / 255.0, alpha: 0.56)
                : NSColor(srgbRed: 0x6E / 255.0, green: 0x6E / 255.0, blue: 0x6E / 255.0, alpha: 0.65),
        ]

        let drawNum: (Int, CGFloat) -> Void = { lineNo, yOrigin in
            let str = "\(lineNo)" as NSString
            let sz = str.size(withAttributes: attrs)
            let pt = NSPoint(x: self.ruleThickness - sz.width - 9, y: yOrigin)
            str.draw(at: pt, withAttributes: attrs)
        }

        if text.length == 0 {
            drawNum(1, insetY - visibleRect.minY + 1)
            return
        }

        let visibleGlyphRange = layoutManager.glyphRange(forBoundingRect: visibleRect, in: textContainer)
        let firstChar = layoutManager.characterIndexForGlyph(at: visibleGlyphRange.location)
        var lineNumber = 1
        var scanIdx = 0
        while scanIdx < firstChar {
            let lineRange = text.lineRange(for: NSRange(location: scanIdx, length: 0))
            scanIdx = NSMaxRange(lineRange)
            lineNumber += 1
        }

        var idx = firstChar
        while idx < text.length {
            let lineRange = text.lineRange(for: NSRange(location: idx, length: 0))
            let glyphIndex = layoutManager.glyphIndexForCharacter(at: lineRange.location)
            if glyphIndex > NSMaxRange(visibleGlyphRange) { break }
            let lineRect = layoutManager.lineFragmentRect(forGlyphAt: glyphIndex, effectiveRange: nil)
            let yPos = lineRect.minY + insetY - visibleRect.minY + 1
            if yPos >= rect.minY - 24 && yPos <= rect.maxY + 24 {
                drawNum(lineNumber, yPos)
            }
            idx = NSMaxRange(lineRange)
            lineNumber += 1
        }

        if text.hasSuffix("\n") {
            let extra = layoutManager.extraLineFragmentRect
            if extra.height > 0 {
                let yPos = extra.minY + insetY - visibleRect.minY + 1
                drawNum(lineNumber, yPos)
            }
        }
    }
}

private final class QryBaseQueryTextView: NSTextView {
    var onAiEditSelection: (() -> Void)?

    override func menu(for event: NSEvent) -> NSMenu? {
        let baseMenu = super.menu(for: event) ?? NSMenu()
        if selectedRange().length > 0, onAiEditSelection != nil {
            let item = NSMenuItem(
                title: "Edit Selection with QryBase AI… (⌘⇧K)",
                action: #selector(handleAiEditSelectionMenu(_:)),
                keyEquivalent: ""
            )
            item.target = self
            baseMenu.insertItem(NSMenuItem.separator(), at: 0)
            baseMenu.insertItem(item, at: 0)
        }
        return baseMenu
    }

    @objc private func handleAiEditSelectionMenu(_ sender: Any?) {
        onAiEditSelection?()
    }
}

/// Native AppKit `NSTextView` query editor powered by Rust `qrybase-core` multi-dialect
/// tokenization (PostgreSQL, MySQL, MariaDB, SQLite, DuckDB, MSSQL, ClickHouse, Redis/Valkey,
/// MongoDB/MQL, Elasticsearch/DynamoDB JSON). Zero WebViews, full native undo/redo & find bar.
struct SyntaxHighlightedQueryEditor: NSViewRepresentable {
    @Binding var text: String
    @Binding var selectedRange: NSRange
    let dialect: String
    let isDarkMode: Bool
    var fontSize: CGFloat = 12.5
    var backgroundHex: UInt32? = nil
    var onAiEditSelection: (() -> Void)? = nil

    init(
        text: Binding<String>,
        selectedRange: Binding<NSRange> = .constant(NSRange(location: 0, length: 0)),
        dialect: String,
        isDarkMode: Bool,
        fontSize: CGFloat = 12.5,
        backgroundHex: UInt32? = nil,
        onAiEditSelection: (() -> Void)? = nil
    ) {
        self._text = text
        self._selectedRange = selectedRange
        self.dialect = dialect
        self.isDarkMode = isDarkMode
        self.fontSize = fontSize
        self.backgroundHex = backgroundHex
        self.onAiEditSelection = onAiEditSelection
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.drawsBackground = true

        let textView = QryBaseQueryTextView()
        textView.delegate = context.coordinator
        textView.onAiEditSelection = onAiEditSelection
        textView.isEditable = true
        textView.isSelectable = true
        textView.isRichText = false
        textView.importsGraphics = false
        textView.allowsUndo = true
        textView.usesFindBar = true
        textView.isIncrementalSearchingEnabled = true

        // Disable smart substitutions that corrupt SQL/JSON/Redis syntax
        textView.isAutomaticQuoteSubstitutionEnabled = false
        textView.isAutomaticDashSubstitutionEnabled = false
        textView.isAutomaticTextReplacementEnabled = false
        textView.isAutomaticSpellingCorrectionEnabled = false
        textView.isContinuousSpellCheckingEnabled = false
        textView.isGrammarCheckingEnabled = false
        textView.smartInsertDeleteEnabled = false

        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.minSize = NSSize(width: 0, height: 0)
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.textContainer?.widthTracksTextView = true
        textView.textContainer?.containerSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude,
            height: CGFloat.greatestFiniteMagnitude
        )
        textView.textContainerInset = NSSize(width: 10, height: 10)
        textView.drawsBackground = true

        scrollView.documentView = textView

        let ruler = LineNumberRulerView(scrollView: scrollView, textView: textView)
        scrollView.verticalRulerView = ruler
        scrollView.hasVerticalRuler = true
        scrollView.rulersVisible = true
        scrollView.contentView.postsBoundsChangedNotifications = true
        context.coordinator.rulerView = ruler
        context.coordinator.observeScroll(clipView: scrollView.contentView)

        context.coordinator.applyAppearance(
            scrollView: scrollView,
            textView: textView,
            isDarkMode: isDarkMode,
            backgroundHex: backgroundHex
        )
        context.coordinator.isUpdatingFromSwiftUI = true
        textView.string = text
        context.coordinator.applyHighlighting(
            to: textView,
            dialect: dialect,
            isDarkMode: isDarkMode,
            fontSize: fontSize
        )
        context.coordinator.isUpdatingFromSwiftUI = false
        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let textView = scrollView.documentView as? NSTextView else { return }
        if let qv = textView as? QryBaseQueryTextView {
            qv.onAiEditSelection = onAiEditSelection
        }

        let themeChanged = context.coordinator.lastDarkMode != isDarkMode
            || context.coordinator.lastBackgroundHex != backgroundHex
        let dialectChanged = context.coordinator.lastDialect != dialect
        let fontChanged = context.coordinator.lastFontSize != fontSize

        if themeChanged {
            context.coordinator.applyAppearance(
                scrollView: scrollView,
                textView: textView,
                isDarkMode: isDarkMode,
                backgroundHex: backgroundHex
            )
        }

        if textView.string != text {
            context.coordinator.isUpdatingFromSwiftUI = true
            let prevRange = textView.selectedRange()
            let fullRange = NSRange(location: 0, length: (textView.string as NSString).length)
            // Route through NSTextView's undo-aware replacement when possible so ⌘Z undoes AI edits cleanly.
            if textView.shouldChangeText(in: fullRange, replacementString: text) {
                textView.textStorage?.replaceCharacters(in: fullRange, with: text)
                textView.didChangeText()
            } else {
                textView.string = text
            }
            context.coordinator.applyHighlighting(
                to: textView,
                dialect: dialect,
                isDarkMode: isDarkMode,
                fontSize: fontSize
            )
            let newLen = (text as NSString).length
            let desired = selectedRange.location != NSNotFound && selectedRange.location + selectedRange.length <= newLen
                ? selectedRange
                : NSRange(
                    location: min(prevRange.location, newLen),
                    length: min(prevRange.length, max(0, newLen - min(prevRange.location, newLen)))
                )
            textView.setSelectedRange(desired)
            context.coordinator.isUpdatingFromSwiftUI = false
        } else if themeChanged || dialectChanged || fontChanged {
            context.coordinator.applyHighlighting(
                to: textView,
                dialect: dialect,
                isDarkMode: isDarkMode,
                fontSize: fontSize
            )
        }
    }

    @MainActor
    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: SyntaxHighlightedQueryEditor
        var isUpdatingFromSwiftUI = false
        var lastDialect: String = ""
        var lastDarkMode: Bool? = nil
        var lastFontSize: CGFloat = 0
        var lastBackgroundHex: UInt32? = nil
        fileprivate weak var rulerView: LineNumberRulerView?

        init(parent: SyntaxHighlightedQueryEditor) {
            self.parent = parent
        }

        func observeScroll(clipView: NSClipView) {
            NotificationCenter.default.addObserver(
                self,
                selector: #selector(handleScrollBoundsDidChange(_:)),
                name: NSView.boundsDidChangeNotification,
                object: clipView
            )
        }

        @objc private func handleScrollBoundsDidChange(_ notification: Notification) {
            rulerView?.needsDisplay = true
        }

        func textDidChange(_ notification: Notification) {
            guard !isUpdatingFromSwiftUI,
                  let textView = notification.object as? NSTextView else { return }
            let current = textView.string
            if parent.text != current {
                parent.text = current
            }
            rulerView?.needsDisplay = true
            // Wait for marked IME text composition to finish before re-attributing storage.
            if !textView.hasMarkedText() {
                applyHighlighting(
                    to: textView,
                    dialect: parent.dialect,
                    isDarkMode: parent.isDarkMode,
                    fontSize: parent.fontSize
                )
            }
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard !isUpdatingFromSwiftUI,
                  let textView = notification.object as? NSTextView else { return }
            let range = textView.selectedRange()
            if parent.selectedRange != range {
                DispatchQueue.main.async { [weak self] in
                    guard let self else { return }
                    if self.parent.selectedRange != range {
                        self.parent.selectedRange = range
                    }
                }
            }
        }

        func applyAppearance(
            scrollView: NSScrollView,
            textView: NSTextView,
            isDarkMode: Bool,
            backgroundHex: UInt32?
        ) {
            let bgHex = backgroundHex ?? (isDarkMode ? 0x1E1E1E : 0xFFFFFF)
            let bg = Self.nsColor(hex: bgHex)
            scrollView.backgroundColor = bg
            textView.backgroundColor = bg
            rulerView?.isDarkMode = isDarkMode
            rulerView?.bgHex = bgHex
            rulerView?.needsDisplay = true
            textView.insertionPointColor = isDarkMode ? .white : .black
            textView.selectedTextAttributes = [
                .backgroundColor: isDarkMode
                    ? NSColor(srgbRed: 0.24, green: 0.24, blue: 0.24, alpha: 1.0)
                    : NSColor(srgbRed: 0.85, green: 0.85, blue: 0.85, alpha: 1.0),
            ]
            lastBackgroundHex = backgroundHex
        }

        func applyHighlighting(
            to textView: NSTextView,
            dialect: String,
            isDarkMode: Bool,
            fontSize: CGFloat
        ) {
            lastDialect = dialect
            lastDarkMode = isDarkMode
            lastFontSize = fontSize
            rulerView?.needsDisplay = true

            guard let storage = textView.textStorage else { return }
            let src = textView.string
            let fullLen = (src as NSString).length

            let baseFont = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
            let keywordFont = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .semibold)
            let commentFont = NSFontManager.shared.convert(baseFont, toHaveTrait: .italicFontMask)
            let baseColor = isDarkMode ? Self.nsColor(hex: 0xEAEAEA) : Self.nsColor(hex: 0x1A1A1A)

            let paragraph = NSMutableParagraphStyle()
            paragraph.lineHeightMultiple = 1.28

            let baseAttrs: [NSAttributedString.Key: Any] = [
                .font: baseFont,
                .foregroundColor: baseColor,
                .paragraphStyle: paragraph,
            ]
            textView.typingAttributes = baseAttrs

            guard fullLen > 0 else { return }

            let tokens = (try? QryBaseCore.highlightTokens(src, dialect: dialect)) ?? []

            storage.beginEditing()
            storage.setAttributes(baseAttrs, range: NSRange(location: 0, length: fullLen))

            for token in tokens {
                if token.kind == "whitespace" { continue }
                guard token.utf16_start >= 0,
                      token.utf16_len > 0,
                      token.utf16_start + token.utf16_len <= fullLen else { continue }
                let range = NSRange(location: token.utf16_start, length: token.utf16_len)
                if let color = Self.tokenColor(for: token.kind, isDarkMode: isDarkMode) {
                    storage.addAttribute(.foregroundColor, value: color, range: range)
                }
                if token.kind == "keyword" {
                    storage.addAttribute(.font, value: keywordFont, range: range)
                } else if token.kind == "comment" {
                    storage.addAttribute(.font, value: commentFont, range: range)
                }
            }
            storage.endEditing()
        }

        private static func tokenColor(for kind: String, isDarkMode: Bool) -> NSColor? {
            if isDarkMode {
                switch kind {
                case "keyword":        return nsColor(hex: 0xFF79C6) // Rose magenta
                case "function":       return nsColor(hex: 0x66D9EF) // Crisp cyan
                case "string_literal": return nsColor(hex: 0x98C379) // Soft emerald
                case "number_literal": return nsColor(hex: 0xE5C07B) // Warm gold
                case "comment":        return nsColor(hex: 0x7A7A7A) // Pure neutral muted gray
                case "parameter":      return nsColor(hex: 0xC678DD) // Soft lavender ($1, JSON keys, Redis keys)
                case "operator":       return nsColor(hex: 0xF0A060) // Warm amber-orange
                case "punctuation":    return nsColor(hex: 0x9A9A9A) // Pure neutral gray
                case "identifier":     return nsColor(hex: 0xEAEAEA) // Pure neutral crisp white
                default:               return nil
                }
            } else {
                switch kind {
                case "keyword":        return nsColor(hex: 0xAF00DB) // Rich violet-magenta
                case "function":       return nsColor(hex: 0x0070C1) // Deep blue
                case "string_literal": return nsColor(hex: 0x16794F) // Rich emerald
                case "number_literal": return nsColor(hex: 0xB45309) // Deep warm amber
                case "comment":        return nsColor(hex: 0x767676) // Pure neutral muted gray
                case "parameter":      return nsColor(hex: 0x7C3AED) // Rich purple
                case "operator":       return nsColor(hex: 0xC2410C) // Deep burnt orange
                case "punctuation":    return nsColor(hex: 0x666666) // Pure neutral gray
                case "identifier":     return nsColor(hex: 0x1A1A1A) // Crisp charcoal
                default:               return nil
                }
            }
        }

        private static func nsColor(hex: UInt32) -> NSColor {
            let r = CGFloat((hex >> 16) & 0xFF) / 255.0
            let g = CGFloat((hex >> 8) & 0xFF) / 255.0
            let b = CGFloat(hex & 0xFF) / 255.0
            return NSColor(srgbRed: r, green: g, blue: b, alpha: 1.0)
        }
    }
}
