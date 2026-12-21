import XCTest
@testable import LanternCore

final class FlameTests: XCTestCase {
    func testBurnDoubles() {
        XCTAssertEqual(Flame(heat: 2).burn(), 4)
    }
}
