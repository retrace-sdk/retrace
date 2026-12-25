import CRetraceFFI
import Foundation

#if canImport(UIKit)
import ObjectiveC
import UIKit
#endif

#if canImport(SwiftUI)
import SwiftUI
#endif

/// Thread-safe registry of SwiftUI screen-space rectangles marked with `.retraceMask()`.
public final class RetraceMaskRegistry: @unchecked Sendable {
    public static let shared = RetraceMaskRegistry()

    private let lock = NSLock()
    private var rects: [UUID: CGRect] = [:]

    private init() {}

    public func update(id: UUID, globalRect: CGRect) {
        lock.lock()
        rects[id] = globalRect
        lock.unlock()
    }

    public func remove(id: UUID) {
        lock.lock()
        rects.removeValue(forKey: id)
        lock.unlock()
    }

    public func currentRects() -> [CGRect] {
        lock.lock()
        let values = Array(rects.values)
        lock.unlock()
        return values
    }

    public func removeAll() {
        lock.lock()
        rects.removeAll()
        lock.unlock()
    }
}

#if canImport(SwiftUI)
private struct RetraceMaskFrameKey: PreferenceKey {
    static let defaultValue: CGRect = .null

    static func reduce(value: inout CGRect, nextValue: () -> CGRect) {
        value = nextValue()
    }
}

private struct RetraceMaskModifier: ViewModifier {
    let enabled: Bool
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content
            .background(
                GeometryReader { proxy in
                    Color.clear.preference(
                        key: RetraceMaskFrameKey.self,
                        value: enabled ? proxy.frame(in: .global) : .null
                    )
                }
            )
            .onPreferenceChange(RetraceMaskFrameKey.self) { rect in
                if enabled && !rect.isNull && rect.width > 0 && rect.height > 0 {
                    RetraceMaskRegistry.shared.update(id: id, globalRect: rect)
                } else {
                    RetraceMaskRegistry.shared.remove(id: id)
                }
            }
            .onDisappear {
                RetraceMaskRegistry.shared.remove(id: id)
            }
    }
}

public extension View {
    /// Marks this SwiftUI view as containing sensitive PII.
    /// Its bounding box is redacted inside native Rust memory before pixels ever touch mmap disk.
    func retraceMask(_ isMasked: Bool = true) -> some View {
        modifier(RetraceMaskModifier(enabled: isMasked))
    }
}
#endif

#if canImport(UIKit)
@MainActor private var retraceMaskedAssocKey: UInt8 = 0

public extension UIView {
    /// Marks this UIKit view as containing sensitive PII to be redacted in native Rust memory.
    var retraceMasked: Bool {
        get {
            (objc_getAssociatedObject(self, &retraceMaskedAssocKey) as? Bool) ?? false
        }
        set {
            objc_setAssociatedObject(
                self,
                &retraceMaskedAssocKey,
                newValue,
                .OBJC_ASSOCIATION_RETAIN_NONATOMIC
            )
        }
    }
}

enum RetraceMaskCollector {
    @MainActor
    static func collect(
        in window: UIWindow,
        paddingPt: CGFloat,
        autoMaskPasswords: Bool,
        outMasks: inout [RetraceMaskRect]
    ) {
        outMasks.removeAll(keepingCapacity: true)
        let bounds = window.bounds
        guard bounds.width > 0, bounds.height > 0 else { return }

        // 1. SwiftUI registered masks (global window/screen coordinate space)
        for rect in RetraceMaskRegistry.shared.currentRects() {
            appendNormalized(rect: rect, in: bounds, padding: paddingPt, out: &outMasks)
        }

        // 2. UIKit hierarchy walk (explicitly marked + automatic sensitive text fields)
        walk(
            view: window,
            window: window,
            windowBounds: bounds,
            padding: paddingPt,
            autoMaskPasswords: autoMaskPasswords,
            out: &outMasks
        )
    }

    @MainActor
    private static func walk(
        view: UIView,
        window: UIWindow,
        windowBounds: CGRect,
        padding: CGFloat,
        autoMaskPasswords: Bool,
        out: inout [RetraceMaskRect]
    ) {
        if view.isHidden || view.alpha < 0.01 { return }

        if view.retraceMasked || (autoMaskPasswords && isSensitiveTextInput(view)) {
            let rectInWindow = view.convert(view.bounds, to: window)
            appendNormalized(rect: rectInWindow, in: windowBounds, padding: padding, out: &out)
            return
        }

        for sub in view.subviews {
            walk(
                view: sub,
                window: window,
                windowBounds: windowBounds,
                padding: padding,
                autoMaskPasswords: autoMaskPasswords,
                out: &out
            )
        }
    }

    @MainActor
    private static func isSensitiveTextInput(_ view: UIView) -> Bool {
        if let tf = view as? UITextField {
            if tf.isSecureTextEntry { return true }
            if let ct = tf.textContentType {
                if ct == .password || ct == .newPassword || ct == .creditCardNumber
                    || ct == .emailAddress || ct == .oneTimeCode
                {
                    return true
                }
            }
        } else if let tv = view as? UITextView {
            if tv.isSecureTextEntry { return true }
            if let ct = tv.textContentType {
                if ct == .password || ct == .newPassword || ct == .creditCardNumber
                    || ct == .emailAddress || ct == .oneTimeCode
                {
                    return true
                }
            }
        }
        return false
    }

    private static func appendNormalized(
        rect: CGRect,
        in windowBounds: CGRect,
        padding: CGFloat,
        out: inout [RetraceMaskRect]
    ) {
        let padded = rect.insetBy(dx: -padding, dy: -padding).intersection(windowBounds)
        guard !padded.isNull, padded.width > 1, padded.height > 1 else { return }
        let nx = Float((padded.minX - windowBounds.minX) / windowBounds.width)
        let ny = Float((padded.minY - windowBounds.minY) / windowBounds.height)
        let nw = Float(padded.width / windowBounds.width)
        let nh = Float(padded.height / windowBounds.height)
        out.append(RetraceMaskRect(x: nx, y: ny, width: nw, height: nh))
    }
}
#endif
