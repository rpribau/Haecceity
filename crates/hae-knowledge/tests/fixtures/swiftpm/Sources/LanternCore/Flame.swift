import Foundation
import Wick

public let defaultHeat = 3

public protocol Burnable {
    func burn() -> Int
}

public struct Flame: Burnable {
    public struct Spark {
        public enum Hue {
            case blue
            case amber
        }

        public func glow() -> Hue { .amber }
    }

    public static let pilot = Flame(heat: defaultHeat)

    let heat: Int

    public init(heat: Int) {
        self.heat = heat
    }

    public func burn() -> Int {
        kindle(heat)
    }
}
