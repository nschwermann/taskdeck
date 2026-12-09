// Renders the app icon. Run from the repo root:
//
//     swift apple/Scripts/make-icon.swift apple/Taskdeck/Resources/Assets.xcassets/AppIcon.appiconset
//
// iOS gets a full-bleed square (the system applies the mask); macOS gets the
// rounded shape inside the standard 1024-point grid, with a soft shadow.
import AppKit
import SwiftUI

struct Glyph: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 70) {
            ForEach(0..<3) { row in
                HStack(spacing: 56) {
                    Image(systemName: row == 2 ? "circle" : "checkmark.circle.fill")
                        .font(.system(size: 120, weight: .semibold))
                    RoundedRectangle(cornerRadius: 22)
                        .frame(width: row == 1 ? 260 : 360, height: 44)
                        .opacity(row == 2 ? 0.55 : 0.95)
                }
            }
        }
        .foregroundStyle(.white)
    }
}

struct Background: View {
    var body: some View {
        LinearGradient(colors: [Color(red: 0.36, green: 0.42, blue: 0.98), Color(red: 0.17, green: 0.22, blue: 0.72)],
                       startPoint: .top, endPoint: .bottom)
    }
}

struct IOSIcon: View {
    var body: some View {
        ZStack { Background(); Glyph() }.frame(width: 1024, height: 1024)
    }
}

struct MacIcon: View {
    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 185, style: .continuous)
                .fill(.black.opacity(0.28))
                .frame(width: 824, height: 824)
                .blur(radius: 14)
                .offset(y: 10)
            ZStack { Background(); Glyph().scaleEffect(0.8) }
                .frame(width: 824, height: 824)
                .clipShape(RoundedRectangle(cornerRadius: 185, style: .continuous))
        }
        .frame(width: 1024, height: 1024)
    }
}

@MainActor
func write(_ view: some View, size: Int, to url: URL) {
    let renderer = ImageRenderer(content: view.frame(width: 1024, height: 1024).scaleEffect(CGFloat(size) / 1024).frame(width: CGFloat(size), height: CGFloat(size)))
    renderer.scale = 1
    guard let image = renderer.cgImage else { fatalError("render failed") }
    let rep = NSBitmapImageRep(cgImage: image)
    try! rep.representation(using: .png, properties: [:])!.write(to: url)
}

let folder = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
var images: [[String: String]] = [["idiom": "universal", "platform": "ios", "size": "1024x1024", "filename": "ios-1024.png"]]
MainActor.assumeIsolated {
    write(IOSIcon(), size: 1024, to: folder.appendingPathComponent("ios-1024.png"))
    for points in [16, 32, 128, 256, 512] {
        for scale in [1, 2] {
            let name = "mac-\(points)@\(scale)x.png"
            write(MacIcon(), size: points * scale, to: folder.appendingPathComponent(name))
            images.append(["idiom": "mac", "size": "\(points)x\(points)", "scale": "\(scale)x", "filename": name])
        }
    }
}
let contents: [String: Any] = ["images": images, "info": ["author": "xcode", "version": 1]]
try JSONSerialization.data(withJSONObject: contents, options: [.prettyPrinted, .sortedKeys])
    .write(to: folder.appendingPathComponent("Contents.json"))
