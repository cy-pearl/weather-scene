import AppKit
import CoreGraphics
import CFrostveil

/// Reads visible macOS windows, Dock geometry, and cursor coordinates in the local
/// top-left coordinate system of a single `NSScreen`.
final class WindowTracker {
    private static let dockSurfaceID: UInt64 = 0xFFFF_FFFF_0000_0001
    private let ownPID = ProcessInfo.processInfo.processIdentifier

    /// Queries on-screen windows ordered front-to-back and converts them to screen-local
    /// top-left coordinates matching `frostveil-core`.
    func captureSurfaces(for screen: NSScreen) -> [FvWindowSurface] {
        guard let displayID = screen.displayID else { return [] }
        let displayBounds = CGDisplayBounds(displayID)
        let menuBarHeight = max(0.0, screen.frame.maxY - screen.visibleFrame.maxY)

        var surfaces: [FvWindowSurface] = []
        surfaces.reserveCapacity(24)

        let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
        if let infoList = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] {
            for info in infoList {
                guard
                    let ownerPIDNum = info[kCGWindowOwnerPID as String] as? NSNumber,
                    pid_t(ownerPIDNum.int32Value) != ownPID,
                    let layerNum = info[kCGWindowLayer as String] as? NSNumber,
                    layerNum.intValue == 0,
                    let windowIDNum = info[kCGWindowNumber as String] as? NSNumber,
                    let boundsDict = info[kCGWindowBounds as String] as? NSDictionary,
                    let cgRect = CGRect(dictionaryRepresentation: boundsDict)
                else {
                    continue
                }

                let windowID = windowIDNum.uint64Value
                let alpha = (info[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 1.0
                if alpha < 0.08 || cgRect.width < 64 || cgRect.height < 28 {
                    continue
                }

                // Skip windows that do not intersect this display.
                if !cgRect.intersects(displayBounds) {
                    continue
                }

                let localX = cgRect.origin.x - displayBounds.origin.x
                let localY = cgRect.origin.y - displayBounds.origin.y

                // Ignore full-screen/maximized windows whose top touches the menu bar with no room.
                if localY <= menuBarHeight + 2 {
                    continue
                }

                surfaces.append(FvWindowSurface(
                    id: windowID,
                    kind: FV_SURFACE_WINDOW.rawValue,
                    x: Float(localX),
                    y: Float(localY),
                    width: Float(cgRect.width),
                    height: Float(cgRect.height),
                    corner_radius: 10.0
                ))
            }
        }

        // Detect bottom Dock height from the delta between screen.frame and visibleFrame.
        let bottomDockHeight = screen.visibleFrame.minY - screen.frame.minY
        if bottomDockHeight > 8.0 {
            let dockY = screen.frame.height - bottomDockHeight
            // Approximate centered Dock pill width if exact AX Dock frame is not queried.
            let dockWidth = min(screen.frame.width * 0.62, max(360.0, screen.frame.width - 260.0))
            let dockX = (screen.frame.width - dockWidth) * 0.5
            surfaces.append(FvWindowSurface(
                id: Self.dockSurfaceID,
                kind: FV_SURFACE_DOCK.rawValue,
                x: Float(dockX),
                y: Float(dockY),
                width: Float(dockWidth),
                height: Float(bottomDockHeight),
                corner_radius: 16.0
            ))
        }

        return surfaces
    }

    /// Converts global AppKit `NSEvent.mouseLocation` (bottom-left origin) into this
    /// screen's local top-left logical coordinates.
    func localCursor(for screen: NSScreen) -> (x: CGFloat, y: CGFloat, active: Bool) {
        let global = NSEvent.mouseLocation
        let frame = screen.frame
        guard frame.contains(global) else {
            return (0, 0, false)
        }
        let localX = global.x - frame.minX
        let localY = frame.maxY - global.y
        return (localX, localY, true)
    }
}

extension NSScreen {
    var displayID: CGDirectDisplayID? {
        guard let number = deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else {
            return nil
        }
        return CGDirectDisplayID(number.uint32Value)
    }
}
