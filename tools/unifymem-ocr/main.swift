import AppKit
import CoreGraphics
import CoreText
import Foundation
import ImageIO
import ScreenCaptureKit
import Vision

struct OcrOutput: Encodable {
    let ok: Bool
    let permission_granted: Bool
    let app_name: String
    let window_title: String
    let idle_secs: Double
    let text: String
    let error: String?

    enum CodingKeys: String, CodingKey {
        case ok
        case permission_granted
        case app_name
        case window_title
        case idle_secs
        case text
        case error
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(ok, forKey: .ok)
        try container.encode(permission_granted, forKey: .permission_granted)
        try container.encode(app_name, forKey: .app_name)
        try container.encode(window_title, forKey: .window_title)
        try container.encode(idle_secs, forKey: .idle_secs)
        try container.encode(text, forKey: .text)
        try container.encode(error, forKey: .error)
    }
}

func emitJSON(_ output: OcrOutput) {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.withoutEscapingSlashes]
    if let data = try? encoder.encode(output), let line = String(data: data, encoding: .utf8) {
        print(line)
    } else {
        print("{\"ok\":false,\"permission_granted\":false,\"app_name\":\"\",\"window_title\":\"\",\"idle_secs\":0,\"text\":\"\",\"error\":\"json_encode_failed\"}")
    }
}

func currentIdleSeconds() -> Double {
    let eventTypes: [CGEventType] = [
        .mouseMoved,
        .leftMouseDown,
        .rightMouseDown,
        .keyDown,
        .flagsChanged,
        .scrollWheel,
    ]
    var minSecs = Double.greatestFiniteMagnitude
    for ev in eventTypes {
        let secs = CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: ev)
        if secs.isFinite && secs >= 0 && secs < minSecs {
            minSecs = secs
        }
    }
    if minSecs == Double.greatestFiniteMagnitude {
        return 0.0
    }
    return (minSecs * 10.0).rounded() / 10.0
}

func frontmostAppInfo() -> (appName: String, pid: pid_t, windowTitle: String) {
    let front = NSWorkspace.shared.frontmostApplication
    let appName = front?.localizedName ?? ""
    let pid = front?.processIdentifier ?? 0
    var windowTitle = ""

    if let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] {
        for info in list {
            let ownerPid = (info[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value ?? 0
            let layer = (info[kCGWindowLayer as String] as? NSNumber)?.intValue ?? -1
            if ownerPid == pid && layer == 0 {
                if let name = info[kCGWindowName as String] as? String, !name.isEmpty {
                    windowTitle = name
                    break
                }
            }
        }
    }

    return (appName, pid, windowTitle)
}

func recognizeText(in image: CGImage) throws -> String {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.recognitionLanguages = ["zh-Hans", "en-US"]
    request.usesLanguageCorrection = true
    request.customWords = [
        "UnifyMem",
        "unifymem",
        "oMLX",
        "Ollama",
        "ComfyUI",
        "MLX",
        "LM Studio",
        "Thunderbolt",
    ]

    let handler = VNImageRequestHandler(cgImage: image, options: [:])
    try handler.perform([request])

    let observations = request.results ?? []
    var lines: [String] = []
    lines.reserveCapacity(observations.count)
    for obs in observations {
        if let top = obs.topCandidates(1).first {
            let trimmed = top.string.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                lines.append(trimmed)
            }
        }
    }
    return lines.joined(separator: "\n")
}

func loadImageFromFile(path: String) -> CGImage? {
    let url = URL(fileURLWithPath: path)
    guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else {
        return nil
    }
    return CGImageSourceCreateImageAtIndex(src, 0, nil)
}

func renderSelfTestImage(sampleText: String) -> CGImage? {
    let width = 1280
    let height = 280
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue

    guard let ctx = CGContext(
        data: nil,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: width * 4,
        space: colorSpace,
        bitmapInfo: bitmapInfo
    ) else {
        return nil
    }

    // Crisp white background
    ctx.setFillColor(CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1.0))
    ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))

    // Draw high-contrast black text using CoreText (monospace bold keeps every glyph distinct)
    let font = CTFontCreateWithName("Menlo-Bold" as CFString, 56.0, nil)
    let black = CGColor(red: 0.0, green: 0.0, blue: 0.0, alpha: 1.0)
    let attrs: [CFString: Any] = [
        kCTFontAttributeName: font,
        kCTForegroundColorAttributeName: black,
        kCTLigatureAttributeName: 0,
    ]
    let attrString = CFAttributedStringCreate(nil, sampleText as CFString, attrs as CFDictionary)!
    let line = CTLineCreateWithAttributedString(attrString)
    ctx.textMatrix = .identity
    ctx.textPosition = CGPoint(x: 64.0, y: 112.0)
    CTLineDraw(line, ctx)

    return ctx.makeImage()
}

func captureFrontmostOrMainImage(targetPid: pid_t) async throws -> CGImage {
    let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)

    if let window = content.windows.first(where: { win in
        guard let owning = win.owningApplication else { return false }
        return owning.processID == targetPid
            && win.windowLayer == 0
            && win.isOnScreen
            && win.frame.width >= 120
            && win.frame.height >= 80
    }) {
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let config = SCStreamConfiguration()
        config.width = max(1, Int(window.frame.width))
        config.height = max(1, Int(window.frame.height))
        config.showsCursor = false
        return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
    }

    guard let display = content.displays.first else {
        throw NSError(domain: "unifymem-ocr", code: 2, userInfo: [NSLocalizedDescriptionKey: "no_display_found"])
    }

    let filter = SCContentFilter(display: display, excludingWindows: [])
    let config = SCStreamConfiguration()
    config.width = display.width
    config.height = display.height
    config.showsCursor = false
    return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
}

@main
struct UnifyMemOcrCli {
    static func main() async {
        let args = Array(CommandLine.arguments.dropFirst())

        if args.contains("--self-test") {
            let sample = "UnifyMem Global Memory 2026"
            guard let img = renderSelfTestImage(sampleText: sample) else {
                emitJSON(OcrOutput(
                    ok: false,
                    permission_granted: CGPreflightScreenCaptureAccess(),
                    app_name: "self-test",
                    window_title: "Vision OCR Self-Test",
                    idle_secs: 0.0,
                    text: "",
                    error: "failed_to_render_self_test_image"
                ))
                exit(1)
            }

            do {
                let recognized = try recognizeText(in: img)
                let matched = recognized.localizedCaseInsensitiveContains("UnifyMem")
                emitJSON(OcrOutput(
                    ok: matched,
                    permission_granted: CGPreflightScreenCaptureAccess(),
                    app_name: "self-test",
                    window_title: "Vision OCR Self-Test",
                    idle_secs: 0.0,
                    text: recognized,
                    error: matched ? nil : "self_test_expected_UnifyMem_in_ocr_output"
                ))
                exit(matched ? 0 : 1)
            } catch {
                emitJSON(OcrOutput(
                    ok: false,
                    permission_granted: CGPreflightScreenCaptureAccess(),
                    app_name: "self-test",
                    window_title: "Vision OCR Self-Test",
                    idle_secs: 0.0,
                    text: "",
                    error: "vision_ocr_error: \(error.localizedDescription)"
                ))
                exit(1)
            }
        }

        if let idx = args.firstIndex(of: "--ocr-image") {
            let path = (idx + 1 < args.count) ? args[idx + 1] : ""
            guard !path.isEmpty, let img = loadImageFromFile(path: path) else {
                emitJSON(OcrOutput(
                    ok: false,
                    permission_granted: CGPreflightScreenCaptureAccess(),
                    app_name: "ocr-image",
                    window_title: path,
                    idle_secs: 0.0,
                    text: "",
                    error: "failed_to_load_image: \(path)"
                ))
                exit(1)
            }

            do {
                let recognized = try recognizeText(in: img)
                emitJSON(OcrOutput(
                    ok: true,
                    permission_granted: CGPreflightScreenCaptureAccess(),
                    app_name: "ocr-image",
                    window_title: URL(fileURLWithPath: path).lastPathComponent,
                    idle_secs: 0.0,
                    text: recognized,
                    error: nil
                ))
                exit(0)
            } catch {
                emitJSON(OcrOutput(
                    ok: false,
                    permission_granted: CGPreflightScreenCaptureAccess(),
                    app_name: "ocr-image",
                    window_title: URL(fileURLWithPath: path).lastPathComponent,
                    idle_secs: 0.0,
                    text: "",
                    error: "vision_ocr_error: \(error.localizedDescription)"
                ))
                exit(1)
            }
        }

        if args.contains("--request-permission") {
            _ = CGRequestScreenCaptureAccess()
        }

        let front = frontmostAppInfo()
        let idle = currentIdleSeconds()
        let granted = CGPreflightScreenCaptureAccess()

        if args.contains("--check") || args.contains("--request-permission") {
            emitJSON(OcrOutput(
                ok: true,
                permission_granted: granted,
                app_name: front.appName,
                window_title: front.windowTitle,
                idle_secs: idle,
                text: "",
                error: granted ? nil : "screen_recording_permission_required"
            ))
            exit(0)
        }

        if !granted {
            emitJSON(OcrOutput(
                ok: false,
                permission_granted: false,
                app_name: front.appName,
                window_title: front.windowTitle,
                idle_secs: idle,
                text: "",
                error: "screen_recording_permission_required"
            ))
            exit(0)
        }

        do {
            let image = try await captureFrontmostOrMainImage(targetPid: front.pid)
            let recognized = try recognizeText(in: image)
            emitJSON(OcrOutput(
                ok: true,
                permission_granted: true,
                app_name: front.appName,
                window_title: front.windowTitle,
                idle_secs: idle,
                text: recognized,
                error: nil
            ))
            exit(0)
        } catch {
            emitJSON(OcrOutput(
                ok: false,
                permission_granted: true,
                app_name: front.appName,
                window_title: front.windowTitle,
                idle_secs: idle,
                text: "",
                error: "capture_or_ocr_failed: \(error.localizedDescription)"
            ))
            exit(0)
        }
    }
}
