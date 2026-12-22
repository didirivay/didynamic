import SwiftUI

public enum IslandScreenEdge: String, CaseIterable, Sendable {
    case top
    case bottom
    case left
    case right

    public var label: String {
        rawValue.capitalized
    }
}

public struct RGBHex: Sendable, Equatable {
    public let hex: UInt32

    public init(_ hex: UInt32) {
        self.hex = hex
    }

    public var red: Double { Double((hex >> 16) & 0xFF) / 255.0 }
    public var green: Double { Double((hex >> 8) & 0xFF) / 255.0 }
    public var blue: Double { Double(hex & 0xFF) / 255.0 }

    public var color: Color {
        Color(.sRGB, red: red, green: green, blue: blue, opacity: 1.0)
    }

    public var relativeLuminance: Double {
        func linearize(_ channel: Double) -> Double {
            if channel <= 0.03928 {
                return channel / 12.92
            }
            return pow((channel + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linearize(red) + 0.7152 * linearize(green) + 0.0722 * linearize(blue)
    }

    public func contrastRatio(against other: RGBHex) -> Double {
        let l1 = relativeLuminance
        let l2 = other.relativeLuminance
        let hi = max(l1, l2)
        let lo = min(l1, l2)
        return (hi + 0.05) / (lo + 0.05)
    }

    public func alphaComposite(alpha: Double, over bg: RGBHex) -> RGBHex {
        func blend(_ shift: UInt32) -> UInt32 {
            let fgC = Double((hex >> shift) & 0xFF)
            let bgC = Double((bg.hex >> shift) & 0xFF)
            let out = (fgC * alpha + bgC * (1.0 - alpha)).rounded()
            return UInt32(min(255.0, max(0.0, out)))
        }
        return RGBHex((blend(16) << 16) | (blend(8) << 8) | blend(0))
    }
}

/// Solid black island, matching the Windows Dynamic Island. Liquid Glass belongs to the music player only.
public struct IslandPalette: Sendable, Equatable {
    public let shellHex: RGBHex
    public let cardFillOpacity: Double
    public let hairlineOpacity: Double
    public let inkPrimaryHex: RGBHex
    public let inkSecondaryHex: RGBHex
    public let inkMutedHex: RGBHex
    public let accentHex: RGBHex
    public let brandCrimsonHex: RGBHex
    public let brandSlateHex: RGBHex
    public let ctaInkHex: RGBHex

    public static let outerShellRadius: CGFloat = 26
    public static let cardRadius: CGFloat = 16
    public static let controlRadius: CGFloat = 12

    public static let black = IslandPalette(
        shellHex: RGBHex(0x000000),
        cardFillOpacity: 0.06,
        hairlineOpacity: 0.085,
        inkPrimaryHex: RGBHex(0xF5F5F7),
        inkSecondaryHex: RGBHex(0xB0B0B2),
        inkMutedHex: RGBHex(0x8E8E90),
        accentHex: RGBHex(0xFF375F),
        brandCrimsonHex: RGBHex(0x8A223E),
        brandSlateHex: RGBHex(0x3E485C),
        ctaInkHex: RGBHex(0xFFFFFF)
    )

    public var shell: Color { shellHex.color }
    public var cardFill: Color { Color.white.opacity(cardFillOpacity) }
    public var hairline: Color { Color.white.opacity(hairlineOpacity) }
    public var inkPrimary: Color { inkPrimaryHex.color }
    public var inkSecondary: Color { inkSecondaryHex.color }
    public var inkMuted: Color { inkMutedHex.color }
    public var accent: Color { accentHex.color }
    public var brandCrimson: Color { brandCrimsonHex.color }
    public var brandSlate: Color { brandSlateHex.color }
    public var ctaInk: Color { ctaInkHex.color }
}

public extension View {
    /// Opaque black outer shell, compact and expanded.
    func didynamicIslandShell(
        palette: IslandPalette,
        cornerRadius: CGFloat = IslandPalette.outerShellRadius
    ) -> some View {
        self.background(
            palette.shell,
            in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        )
    }

    /// Active indicator that slides between the items of one row.
    func didynamicActiveCapsule(
        palette: IslandPalette,
        morphID: String,
        in namespace: Namespace.ID
    ) -> some View {
        self
            .background(Color.white.opacity(0.14), in: Capsule())
            .matchedGeometryEffect(id: morphID, in: namespace)
    }

    func didynamicCardSurface(
        palette: IslandPalette,
        cornerRadius: CGFloat = IslandPalette.cardRadius
    ) -> some View {
        self
            .background(
                palette.cardFill,
                in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .strokeBorder(palette.hairline, lineWidth: 1)
            )
    }

    @ViewBuilder
    func didynamicIslandButton(prominent: Bool = false) -> some View {
        if prominent {
            self.buttonStyle(.borderedProminent)
        } else {
            self.buttonStyle(.bordered)
        }
    }
}
