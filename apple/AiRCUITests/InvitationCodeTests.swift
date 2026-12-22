import CoreImage
import XCTest

/// Draws invitations as codes and reads them back, without the application.
final class InvitationCodeTests: XCTestCase {
    private let long = "invite:0001" + String(repeating: "9af03c", count: 730)

    private func decode(_ text: String) throws -> String {
        let code = try XCTUnwrap(InvitationCode.image(of: text))
        // Enlarged with the empty border, as the application shows it.
        let image = CIImage(cgImage: code).samplingNearest()
            .transformed(by: CGAffineTransform(scaleX: 6, y: 6))
        let page = image.composited(over: CIImage(color: .white).cropped(to: image.extent.insetBy(dx: -60, dy: -60)))
        let detector = try XCTUnwrap(
            CIDetector(
                ofType: CIDetectorTypeQRCode, context: CIContext(),
                options: [CIDetectorAccuracy: CIDetectorAccuracyHigh]))
        let found = detector.features(in: page).compactMap { ($0 as? CIQRCodeFeature)?.messageString }
        return try XCTUnwrap(found.first)
    }

    func testACompactInvitationIsOneCode() throws {
        let invitation = "invite:v4." + String(repeating: "aB3-_x", count: 36)
        let parts = InvitationCode.parts(of: invitation)
        XCTAssertEqual(parts, [invitation])
        var reader = InvitationReader()
        XCTAssertEqual(reader.read(try decode(parts[0])), .invitation(invitation))
    }

    func testALongInvitationIsReadFromPartsInAnyOrder() throws {
        let parts = InvitationCode.parts(of: long)
        XCTAssertEqual(parts.count, 8)
        var reader = InvitationReader()
        for (index, part) in parts.dropFirst().reversed().enumerated() {
            XCTAssertEqual(reader.read(try decode(part)), .partial(read: index + 1, of: 8))
        }
        XCTAssertEqual(reader.read(parts[3]), .partial(read: 7, of: 8), "a part read twice counts once")
        XCTAssertEqual(reader.read(try decode(parts[0])), .invitation(long))
    }

    func testPartsOfTwoInvitationsDoNotMix() {
        let first = InvitationCode.parts(of: long)
        let second = InvitationCode.parts(of: long + "00")
        var reader = InvitationReader()
        for part in first.dropLast() { _ = reader.read(part) }
        XCTAssertEqual(reader.read(second[7]), .partial(read: 1, of: 8))
    }

    func testADamagedPartGivesNoInvitation() {
        var parts = InvitationCode.parts(of: long)
        parts[2] = String(parts[2].dropLast()) + (parts[2].hasSuffix("0") ? "1" : "0")
        var reader = InvitationReader()
        XCTAssertEqual(parts.map { reader.read($0) }.last, .unrelated)
    }

    func testOtherCodesAreRefused() {
        var reader = InvitationReader()
        for text in ["", "https://example.com", "AIRC1:X:1:2:INVITE", "AIRC1:000000000000:3:2:A", "AIRC2:000000000000:1:2:A"] {
            XCTAssertEqual(reader.read(text), .unrelated)
        }
    }
}
