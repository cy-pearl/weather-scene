import AppKit
import MetalKit
import CFrostveil

/// Manages one transparent, click-through overlay `NSWindow` bound to a single `NSScreen`.
final class OverlayScreenController {
    let window: NSWindow
    let mtkView: MTKView
    let renderer: MetalRenderer?

    init(
        screen: NSScreen,
        config: FvConfig,
        showInScreenshots: Bool,
        showOverFullScreen: Bool
    ) {
        let frame = screen.frame
        let win = NSWindow(
            contentRect: frame,
            styleMask: [.borderless],
            backing: .buffered,
            defer: false,
            screen: screen
        )

        win.setFrame(frame, display: true)
        win.isOpaque = false
        win.backgroundColor = .clear
        win.hasShadow = false
        win.ignoresMouseEvents = true
        win.isReleasedWhenClosed = false
        win.level = .floating
        win.sharingType = showInScreenshots ? .readOnly : .none

        var behavior: NSWindow.CollectionBehavior = [
            .canJoinAllSpaces,
            .stationary,
            .ignoresCycle,
        ]
        if showOverFullScreen {
            behavior.insert(.fullScreenAuxiliary)
        }
        win.collectionBehavior = behavior

        let view = MTKView(frame: NSRect(origin: .zero, size: frame.size))
        view.autoresizingMask = [.width, .height]
        view.colorPixelFormat = .bgra8Unorm
        view.preferredFramesPerSecond = Self.preferredFPS(for: screen)
        view.enableSetNeedsDisplay = false
        view.isPaused = false
        win.contentView = view

        self.window = win
        self.mtkView = view
        self.renderer = MetalRenderer(mtkView: view, screen: screen, config: config)

        win.orderFrontRegardless()
    }

    private static func preferredFPS(for screen: NSScreen) -> Int {
        if ProcessInfo.processInfo.isLowPowerModeEnabled {
            return 30
        }
        return min(max(screen.maximumFramesPerSecond, 60), 120)
    }

    func updateConfig(_ config: FvConfig) {
        renderer?.updateConfig(config)
    }

    func setShowInScreenshots(_ visible: Bool) {
        // `.none` hides the overlay cleanly from screenshots and screen-sharing streams.
        window.sharingType = visible ? .readOnly : .none
    }

    func setShowOverFullScreen(_ enabled: Bool) {
        if enabled {
            window.collectionBehavior.insert(.fullScreenAuxiliary)
        } else {
            window.collectionBehavior.remove(.fullScreenAuxiliary)
        }
    }

    func setPaused(_ paused: Bool) {
        mtkView.isPaused = paused
        renderer?.setPaused(paused)
    }

    func refreshFrameRate(for screen: NSScreen) {
        mtkView.preferredFramesPerSecond = Self.preferredFPS(for: screen)
    }

    func clearSnow() {
        renderer?.clearSnow()
    }

    func close() {
        mtkView.isPaused = true
        window.orderOut(nil)
        window.close()
    }
}
