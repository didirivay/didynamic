import Foundation
import XCTest
@testable import DidynamicMacIsland

final class IslandContractTests: XCTestCase {
    func testBlackPalettePassesWcag22AaContrast() {
        let pal = IslandPalette.black
        XCTAssertEqual(pal.shellHex, RGBHex(0x000000))
        let card = RGBHex(0xFFFFFF).alphaComposite(alpha: pal.cardFillOpacity, over: pal.shellHex)
        for ink in [pal.inkPrimaryHex, pal.inkSecondaryHex, pal.inkMutedHex, pal.accentHex] {
            XCTAssertGreaterThanOrEqual(ink.contrastRatio(against: card), 4.5)
        }
        XCTAssertGreaterThanOrEqual(pal.ctaInkHex.contrastRatio(against: pal.brandCrimsonHex), 4.5)
    }

    func testRemotePortIsReadFromSettings() throws {
        let file = FileManager.default.temporaryDirectory
            .appendingPathComponent("didynamic-macos-test-\(UUID().uuidString).properties")
        defer { try? FileManager.default.removeItem(at: file) }
        try "remoteApiPort=8791\nvolume=0.65\n".write(to: file, atomically: true, encoding: .utf8)
        XCTAssertEqual(DesktopSettingsSync.readRemotePort(at: file), 8791)
        XCTAssertEqual(DesktopSettingsSync.readProperties(at: file)["volume"], "0.65")
    }
}
