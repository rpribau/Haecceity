// Draws the app's icon from the project's mark. On a Mac, from the repository root:
//
//   swift packaging/icon.swift docs/assets/logo.png packaging
//
// It writes macos/Haecceity.icns and linux/haecceity.png there: a square of the mark on its own paper, in the
// rounded shape of a Mac icon (824 of 1024 points, radius 185).
import AppKit

let (logo, out) = (CommandLine.arguments[1], CommandLine.arguments[2])
let mark = NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: logo)))!.cgImage!
// Both heads, as large as they go: x, y, side in the logo's 720 x 589 pixels.
let square = mark.cropping(to: CGRect(x: 155, y: 50, width: 490, height: 490))!
let srgb = CGColorSpace(name: CGColorSpace.sRGB)!

func png(_ side: Int, _ path: String) {
    let c = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0, space: srgb,
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let k = CGFloat(side) / 1024
    c.interpolationQuality = .high
    c.scaleBy(x: k, y: k)
    let shape = CGRect(x: 100, y: 100, width: 824, height: 824)
    c.addPath(CGPath(roundedRect: shape, cornerWidth: 185, cornerHeight: 185, transform: nil))
    c.clip()
    c.setFillColor(CGColor(srgbRed: 0xf6 / 255, green: 0xf6 / 255, blue: 0xf6 / 255, alpha: 1))
    c.fill(shape)
    c.draw(square, in: shape)
    let data = NSBitmapImageRep(cgImage: c.makeImage()!).representation(using: .png, properties: [:])!
    try! data.write(to: URL(fileURLWithPath: path))
}

let set = NSTemporaryDirectory() + "haecceity-\(getpid()).iconset"
try! FileManager.default.createDirectory(atPath: set, withIntermediateDirectories: true)
// No 512-point image: the mark has 490 pixels, and the drawn-up copy alone would add 0.9 MB to the download.
for size in [16, 32, 128, 256] {
    png(size, "\(set)/icon_\(size)x\(size).png")
    png(size * 2, "\(set)/icon_\(size)x\(size)@2x.png")
}
let icns = Process()
icns.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
icns.arguments = ["-c", "icns", "-o", "\(out)/macos/Haecceity.icns", set]
try! icns.run()
icns.waitUntilExit()
png(512, "\(out)/linux/haecceity.png")
try! FileManager.default.removeItem(atPath: set)
exit(icns.terminationStatus)
