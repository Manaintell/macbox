import CoreGraphics
import Foundation
import ImageIO
import ScreenCaptureKit

/// Window enumeration and screenshots. The deployment target is macOS 14, so
/// `SCScreenshotManager` is always available; the deprecated `CGWindowListCreateImage`
/// path is intentionally not used.
public enum Capture {
    public static func onScreenWindows() -> [WindowInfo] {
        guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
            as? [[String: Any]] else { return [] }
        return list.compactMap { d in
            guard let id = d[kCGWindowNumber as String] as? UInt32,
                  let pid = d[kCGWindowOwnerPID as String] as? Int32,
                  let b = d[kCGWindowBounds as String] as? NSDictionary,
                  let rect = CGRect(dictionaryRepresentation: b) else { return nil }
            return WindowInfo(windowId: id, pid: pid, title: d[kCGWindowName as String] as? String, frame: Rect(rect),
                              layer: d[kCGWindowLayer as String] as? Int ?? 0,
                              onScreen: d[kCGWindowIsOnscreen as String] as? Bool ?? true)
        }
    }

    /// PNG of a single window, at the display's native pixel scale, without the cursor.
    public static func windowPNG(windowId: UInt32) async throws -> Data {
        let content: SCShareableContent
        do {
            content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        } catch {
            throw APIError.permissionDenied("screen_recording_not_granted",
                                            "ScreenCaptureKit refused: \(error.localizedDescription). Grant Screen Recording to macbox-host.")
        }
        guard let w = content.windows.first(where: { $0.windowID == windowId }) else {
            throw APIError.notFound("window \(windowId) is not capturable (off-screen or closed)")
        }
        let filter = SCContentFilter(desktopIndependentWindow: w)
        let cfg = SCStreamConfiguration()
        let scale = CGFloat(filter.pointPixelScale)
        cfg.width = max(1, Int(filter.contentRect.width * scale))
        cfg.height = max(1, Int(filter.contentRect.height * scale))
        cfg.showsCursor = false
        let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
        return try png(image)
    }

    public static func png(_ image: CGImage) throws -> Data {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data as CFMutableData, "public.png" as CFString, 1, nil) else {
            throw APIError.internalError("cannot create PNG encoder")
        }
        CGImageDestinationAddImage(dest, image, nil)
        guard CGImageDestinationFinalize(dest) else { throw APIError.internalError("PNG encoding failed") }
        return data as Data
    }

    public static var screenRecordingGranted: Bool { CGPreflightScreenCaptureAccess() }
}
