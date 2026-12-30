// Draws the app's icons from the project's mark. On a Mac, from the repository root:
//
//   swift -O packaging/icon.swift docs/assets/logo.png packaging [master.png]
//
// It writes macos/Haecceity.icns and linux/haecceity.png there, the page's copy (Settings, About) in
// ui/src/icons/haecceity.png, and the 1024-pixel master when a third path is given.
//
// The mark is the whole logo, never a crop, in its two inks. The logo has 720 x 589 pixels and a printed grain, so it is
// not scaled: the black figure is traced to a smooth edge and the red one is put back on its grid of square pixels.
import AppKit
import SwiftUI
import zlib

let args = CommandLine.arguments
let srgb = CGColorSpace(name: CGColorSpace.sRGB)!

func canvas(_ w: Int, _ h: Int) -> CGContext {
    CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: srgb,
              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
}

func big(_ n: Int) -> Data { withUnsafeBytes(of: UInt32(n).bigEndian) { Data($0) } }

/// The picture as a PNG file, packed as tight as zlib goes and without the row filters, which suit photographs: these
/// flat colours come out at a third of the size that AppKit writes.
func png(_ c: CGContext) -> Data {
    let p = c.data!.assumingMemoryBound(to: UInt8.self)
    var rows = [UInt8]()
    for y in 0..<c.height {
        rows.append(0)
        for i in stride(from: y * c.bytesPerRow, to: y * c.bytesPerRow + c.width * 4, by: 4) {
            let a = Int(p[i + 3])
            for j in 0..<3 { rows.append(a == 0 ? 0 : UInt8(min(255, (Int(p[i + j]) * 255 + a / 2) / a))) }
            rows.append(UInt8(a))
        }
    }
    var size = compressBound(uLong(rows.count))
    var packed = [UInt8](repeating: 0, count: Int(size))
    precondition(compress2(&packed, &size, rows, uLong(rows.count), 9) == Z_OK)
    func chunk(_ name: String, _ body: Data) -> Data {
        let named = Data(name.utf8) + body
        return big(body.count) + named + big(Int(crc32(0, [UInt8](named), uInt(named.count))))
    }
    return Data([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
        + chunk("IHDR", big(c.width) + big(c.height) + Data([8, 6, 0, 0, 0]))
        + chunk("sRGB", Data([0])) + chunk("IDAT", Data(packed.prefix(Int(size)))) + chunk("IEND", Data())
}

func write(_ data: Data, _ path: String) { try! data.write(to: URL(fileURLWithPath: path)) }

// ---- The logo as two inks, 0 to 1 a pixel -------------------------------------------------------------------------

struct Field {
    let w: Int, h: Int
    var v: [Float]
    subscript(_ x: Int, _ y: Int) -> Float { v[min(h - 1, max(0, y)) * w + min(w - 1, max(0, x))] }

    /// Each pixel from the square of `r` around it.
    func map(_ r: Int, _ f: ([Float]) -> Float) -> Field {
        var out = self
        for y in 0..<h { for x in 0..<w {
            out.v[y * w + x] = f((-r...r).flatMap { dy in (-r...r).map { self[x + $0, y + dy] } })
        } }
        return out
    }
    /// The middle value of nine: the grain goes, edges and corners stay.
    func median() -> Field { map(1) { $0.sorted()[4] } }
    func blur(_ s: Float) -> Field {
        let r = Int((s * 3).rounded(.up))
        let k = (-r...r).flatMap { dy in (-r...r).map { exp(-Float($0 * $0 + dy * dy) / (2 * s * s)) } }
        let sum = k.reduce(0, +)
        return map(r) { zip($0, k).reduce(0) { $0 + $1.0 * $1.1 } / sum }
    }
    /// Without the patches of ink or of paper (pixels joined by their sides) smaller than `least` pixels.
    func clean(_ least: Int) -> Field {
        var out = self
        var seen = [Bool](repeating: false, count: v.count)
        for start in v.indices where !seen[start] {
            var (patch, next) = ([start], 0)
            seen[start] = true
            while next < patch.count {
                let (x, y) = (patch[next] % w, patch[next] / w)
                next += 1
                for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] where nx >= 0 && ny >= 0 && nx < w && ny < h {
                    let n = ny * w + nx
                    if !seen[n], (v[n] > 0.5) == (v[start] > 0.5) {
                        seen[n] = true
                        patch.append(n)
                    }
                }
            }
            if patch.count < least { for i in patch { out.v[i] = v[start] > 0.5 ? 0 : 1 } }
        }
        return out
    }
    /// The value between pixels (cubic), so an edge has no steps of the logo's own pixels.
    func at(_ x: Float, _ y: Float) -> Float {
        let (x0, y0) = (Int(x.rounded(.down)), Int(y.rounded(.down)))
        func cubic(_ a: Float, _ b: Float, _ c: Float, _ d: Float, _ t: Float) -> Float {
            b + 0.5 * t * (c - a + t * (2 * a - 5 * b + 4 * c - d + t * (3 * (b - c) + d - a)))
        }
        func row(_ j: Int) -> Float {
            cubic(self[x0 - 1, j], self[x0, j], self[x0 + 1, j], self[x0 + 2, j], x - Float(x0))
        }
        return cubic(row(y0 - 1), row(y0), row(y0 + 1), row(y0 + 2), y - Float(y0))
    }
}

let logo = NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: args[1])))!.cgImage!
let (w, h) = (logo.width, logo.height)
precondition(w == 720 && h == 589, "the numbers below are for the 720 x 589 logo")
let source = canvas(w, h)
source.draw(logo, in: CGRect(x: 0, y: 0, width: w, height: h))
let pixels = source.data!.assumingMemoryBound(to: UInt8.self)
var (black, red) = (Field(w: w, h: h, v: []), Field(w: w, h: h, v: []))
for i in 0..<w * h {
    let (r, g, b) = (Float(pixels[i * 4]), Float(pixels[i * 4 + 1]), Float(pixels[i * 4 + 2]))
    let ink = max(0, min(1, (r - (g + b) / 2) / 140))
    red.v.append(ink)
    black.v.append(max(0, min(1, (246 - r) / 210)) * (1 - ink))
}

// ---- The red figure's pixels: 5.85 of the logo's a side, and the paper line that the black figure keeps clear ------

let (pitch, gridX, gridY): (Float, Float, Float) = (5.85, 5.6 - 5.85, 4.85 - 5.85)
let solid = black.median().median().blur(1)
let line = Field(w: w, h: h, v: solid.map(9) { square in
    square.enumerated().contains { i, v in
        let (dx, dy) = (i % 19 - 9, i / 19 - 9)
        return v > 0.5 && dx * dx + dy * dy <= 72
    } ? 1 : 0
}.v)
var cells = Field(w: Int(Float(w) / pitch) + 2, h: Int(Float(h) / pitch) + 2, v: [])
for j in 0..<cells.h { for i in 0..<cells.w {
    var (sum, n): (Float, Float) = (0, 0)
    for y in Int(max(0, Float(j) * pitch + gridY))...Int(Float(j + 1) * pitch + gridY) {
        for x in Int(max(0, Float(i) * pitch + gridX))...Int(Float(i + 1) * pitch + gridX) where x < w && y < 540 && line[x, y] == 0 {
            sum += red[x, y]
            n += 1
        }
    }
    cells.v.append(n >= 2 && sum / n > 0.5 ? 1 : 0)
} }
let gap = line.blur(1.2)

// ---- The mark -----------------------------------------------------------------------------------------------------

let mark = CGRect(x: 61, y: 62, width: 604, height: 478)  // where the two figures are in the logo
let markWidth = 692  // of the 824 of the body, so 66 stay free at each side

/// The two inks alone, `markWidth` pixels wide.
func inks(_ black: Field, _ cells: Field) -> CGImage {
    let scale = Float(markWidth) / Float(mark.width)
    let c = canvas(markWidth, Int((Float(mark.height) * scale).rounded(.up)))
    let out = c.data!.assumingMemoryBound(to: UInt8.self)
    for y in 0..<c.height { for x in 0..<c.width {
        var (k, r): (Float, Float) = (0, 0)
        for v in 0..<4 { for u in 0..<4 {
            let lx = (Float(x) + (Float(u) + 0.5) / 4) / scale - 0.5 + Float(mark.minX)
            let ly = (Float(y) + (Float(v) + 0.5) / 4) / scale - 0.5 + Float(mark.minY)
            if black.at(lx, ly) > 0.5 {
                k += 1 / 16
            } else if ly < 540, cells[Int((lx - gridX) / pitch), Int((ly - gridY) / pitch)] == 1, gap.at(lx, ly) < 0.5 {
                r += 1 / 16
            }
        } }
        let i = (y * c.width + x) * 4
        out[i] = UInt8(0x1a * k + 0xc8 * r)
        out[i + 1] = UInt8(0x1a * k + 0x37 * r)
        out[i + 2] = UInt8(0x1a * k + 0x1f * r)
        out[i + 3] = UInt8(255 * (k + r))
    } }
    return c.makeImage()!
}

let full = inks(black.median().blur(0.7).clean(24), cells.clean(4))
/// The face behind the mosaic as three planes: the light, the shadow around it and the line of the eyes.
func face(_ f: Field) -> Field {
    func shape(_ p: [(Int, Int)]) -> CGPath {
        let path = CGMutablePath()
        path.addLines(between: p.map { CGPoint(x: $0.0, y: $0.1) })
        return path
    }
    let whole = shape([(318, 190), (386, 184), (416, 222), (423, 290), (415, 350), (392, 424), (330, 424), (300, 340), (306, 250)])
    let light = shape([(318, 190), (386, 184), (408, 222), (409, 290), (398, 350), (376, 408), (346, 408), (336, 340), (300, 300), (306, 250)])
    var out = f
    for y in 0..<h { for x in 0..<w {
        let p = CGPoint(x: x, y: y)
        if whole.contains(p) { out.v[y * w + x] = light.contains(p) && !(250..<278).contains(y) ? 0 : 1 }
    } }
    return out
}
// For the picture of 32 pixels, where the mosaic, the lock of light in the hair and an eye are grey smudges.
let plain = inks(face(black.median().clean(700)).blur(2), cells.clean(60))

// ---- The icon -----------------------------------------------------------------------------------------------------

/// A paper body with `inset` (of 1024) around it and the mark in its middle.
func icon(_ side: Int, inset: CGFloat = 100, shadow: Bool = true) -> CGContext {
    let c = canvas(side, side)
    let small = side == 32
    let k = CGFloat(side) / 1024
    let margin = small ? (inset * k).rounded(.down) : inset * k  // whole pixels, for a sharp edge
    let body = CGRect(x: 0, y: 0, width: side, height: side).insetBy(dx: margin, dy: margin)
    // The corner of the system's own icons on macOS 26, measured: 213 of a body of 824, continuous.
    let shape = Path(roundedRect: body, cornerRadius: body.width * 213 / 824, style: .continuous).cgPath
    let paper = [0.992, 0.925].map { CGColor(srgbRed: $0, green: $0, blue: $0, alpha: 1) }
    if shadow {
        // As the system's; macOS 26 puts its own in place of it, an older one draws the file as it is.
        c.saveGState()
        c.setShadow(offset: CGSize(width: 0, height: -10 * k), blur: 28 * k, color: CGColor(gray: 0, alpha: 0.3))
        c.addPath(shape)
        c.setFillColor(paper[1])
        c.fillPath()
        c.restoreGState()
    }
    c.addPath(shape)
    c.clip()
    c.drawLinearGradient(CGGradient(colorsSpace: srgb, colors: paper as CFArray, locations: nil)!,
                         start: CGPoint(x: 0, y: body.maxY), end: CGPoint(x: 0, y: body.minY), options: [])
    let art = small ? plain : full
    // Whole pixels, so the straight foot of the mark is sharp at every size.
    let width = 2 * (body.width * CGFloat(small ? 760 : markWidth) / 824 / 2).rounded()
    let height = width * CGFloat(art.height) / CGFloat(art.width)
    c.interpolationQuality = .high
    c.draw(art, in: CGRect(x: body.midX - width / 2, y: (body.midY - height / 2).rounded(), width: width, height: height))
    return c
}

// The file is a list of entries: a name of 4 letters, a length, a PNG. Written here, because iconutil packs each picture
// again and more than doubles the file. In points: 16@2x, 32@2x, 128, 128@2x, 256, 256@2x, 512, 512@2x. There is no 16
// and no 32 at 1x: macOS 26 puts any icon that has them on a grey tray at those sizes, and draws the next one up without.
let entries = [("ic11", 32), ("ic12", 64), ("ic07", 128), ("ic13", 256), ("ic08", 256), ("ic14", 512), ("ic09", 512), ("ic10", 1024)]
let pictures = Dictionary(uniqueKeysWithValues: Set(entries.map(\.1)).map { ($0, png(icon($0))) })
let list = entries.reduce(Data()) { $0 + Data($1.0.utf8) + big(pictures[$1.1]!.count + 8) + pictures[$1.1]! }
write(Data("icns".utf8) + big(list.count + 8) + list, "\(args[2])/macos/Haecceity.icns")
// Linux: no margin for a shadow, only room to breathe, and no shadow, which the desktop draws.
write(png(icon(512, inset: 48, shadow: false)), "\(args[2])/linux/haecceity.png")
// The page draws it at 96: sharp on a screen of two or more pixels a point. With the shadow, or it has no edge on paper.
write(png(icon(256, inset: 48)), "\(args[2])/../ui/src/icons/haecceity.png")
if args.count > 3 { write(pictures[1024]!, args[3]) }
