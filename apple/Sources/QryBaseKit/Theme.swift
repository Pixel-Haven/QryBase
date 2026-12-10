import SwiftUI

/// Pure-neutral `R = G = B` charcoal & light theme tokens (`docs/DESIGN_SYSTEM.md`).
/// STRICT CONTRACT: Zero blue-grey, zero slate/navy tint anywhere in the UI.
public enum QryBasePalette {
    // Pure Neutral Dark Mode (R = G = B)
    public static let darkRail         = Color(hex: 0x191919)
    public static let darkWelcomeRight = Color(hex: 0x1A1A1A)
    public static let darkToolbar      = Color(hex: 0x1D1D1D)
    public static let darkCanvas       = Color(hex: 0x1E1E1E)
    public static let darkPanel        = Color(hex: 0x222222)
    public static let darkZebra        = Color(hex: 0x232323)
    public static let darkHover        = Color(hex: 0x2A2A2A)
    public static let darkBorder       = Color(hex: 0x333333)
    public static let darkText         = Color(hex: 0xE5E5E5)
    public static let darkMuted        = Color(hex: 0x8E8E8E)
    public static let darkNull         = Color(hex: 0x555555)

    // Pure Neutral Light Mode (R = G = B)
    public static let lightRail         = Color(hex: 0xEBEBEB)
    public static let lightWelcomeRight = Color(hex: 0xF5F5F5)
    public static let lightToolbar      = Color(hex: 0xF2F2F2)
    public static let lightCanvas       = Color(hex: 0xFFFFFF)
    public static let lightPanel        = Color(hex: 0xF5F5F5)
    public static let lightZebra        = Color(hex: 0xF9F9F9)
    public static let lightHover        = Color(hex: 0xEAEAEA)
    public static let lightBorder       = Color(hex: 0xDCDCDC)
    public static let lightText         = Color(hex: 0x1A1A1A)
    public static let lightMuted        = Color(hex: 0x737373)
    public static let lightNull         = Color(hex: 0xA3A3A3)

    // Brand Emerald (WCAG AA on Dark & Light backgrounds)
    public static let brandEmerald      = Color(hex: 0x22C55E)
    public static let lightBrandEmerald = Color(hex: 0x16A34A)

    // Staged Grid Diff Overlays (Never Auto-Commit)
    public static let diffEditBg   = Color(red: 217/255, green: 119/255, blue: 6/255, opacity: 0.24)
    public static let diffDeleteBg = Color(red: 229/255, green: 72/255, blue: 77/255, opacity: 0.24)
    public static let diffInsertBg = Color(red: 34/255, green: 197/255, blue: 94/255, opacity: 0.22)
}

/// Active theme tokens switching cleanly between pure-neutral Dark and pure-neutral Light modes.
public struct QryBaseTheme: Sendable {
    public let isDark: Bool
    public let rail: Color
    public let welcomeRight: Color
    public let toolbar: Color
    public let canvas: Color
    public let panel: Color
    public let zebra: Color
    public let hover: Color
    public let border: Color
    public let text: Color
    public let muted: Color
    public let nullText: Color
    public let emerald: Color

    public static let dark = QryBaseTheme(
        isDark: true,
        rail: QryBasePalette.darkRail,
        welcomeRight: QryBasePalette.darkWelcomeRight,
        toolbar: QryBasePalette.darkToolbar,
        canvas: QryBasePalette.darkCanvas,
        panel: QryBasePalette.darkPanel,
        zebra: QryBasePalette.darkZebra,
        hover: QryBasePalette.darkHover,
        border: QryBasePalette.darkBorder,
        text: QryBasePalette.darkText,
        muted: QryBasePalette.darkMuted,
        nullText: QryBasePalette.darkNull,
        emerald: QryBasePalette.brandEmerald
    )

    public static let light = QryBaseTheme(
        isDark: false,
        rail: QryBasePalette.lightRail,
        welcomeRight: QryBasePalette.lightWelcomeRight,
        toolbar: QryBasePalette.lightToolbar,
        canvas: QryBasePalette.lightCanvas,
        panel: QryBasePalette.lightPanel,
        zebra: QryBasePalette.lightZebra,
        hover: QryBasePalette.lightHover,
        border: QryBasePalette.lightBorder,
        text: QryBasePalette.lightText,
        muted: QryBasePalette.lightMuted,
        nullText: QryBasePalette.lightNull,
        emerald: QryBasePalette.lightBrandEmerald
    )
}

public enum ConnectionEnvironment: String, Codable, CaseIterable, Sendable {
    case production
    case staging
    case local

    public var label: String { rawValue.uppercased() }

    public var bannerBackground: Color {
        switch self {
        case .production: return Color(hex: 0x7A0909)
        case .staging:    return Color(hex: 0x78350F)
        case .local:      return Color(hex: 0x134E2A)
        }
    }

    public var bannerBorder: Color {
        switch self {
        case .production: return Color(hex: 0xB91C1C)
        case .staging:    return Color(hex: 0xB45309)
        case .local:      return Color(hex: 0x22C55E)
        }
    }

    public var accent: Color {
        switch self {
        case .production: return Color(hex: 0xE5484D)
        case .staging:    return Color(hex: 0xD97706)
        case .local:      return Color(hex: 0x22C55E)
        }
    }
}

public extension Color {
    init(hex: UInt32, alpha: Double = 1.0) {
        let r = Double((hex >> 16) & 0xFF) / 255.0
        let g = Double((hex >> 8) & 0xFF) / 255.0
        let b = Double(hex & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: alpha)
    }
}
