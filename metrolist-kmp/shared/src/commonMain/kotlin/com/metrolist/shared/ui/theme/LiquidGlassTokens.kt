package com.metrolist.shared.ui.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.unit.dp

object LiquidGlassShapes {
    val OuterShellCorner = 26.dp
    val PanelCorner = 20.dp
    val CardCorner = 16.dp
    val ControlCorner = 12.dp

    val OuterShellShape = RoundedCornerShape(OuterShellCorner)
    val CardShape = RoundedCornerShape(CardCorner)
    val ControlShape = RoundedCornerShape(ControlCorner)
}

@Immutable
data class LiquidGlassPalette(
    val isDark: Boolean,
    val shellSolid: Color,
    val shellScrim: Color,
    val popoverScrim: Color,
    /** Over artwork, so the brightest or darkest cover stays within the range [panelTint] was chosen for. */
    val backdropScrim: Color,
    /** Over the scrimmed artwork backdrop. */
    val panelTint: Color,
    /** Over arbitrary scrolling content. */
    val lensTint: Color,
    val childBg: Color,
    val childHover: Color,
    val rimBorder: Color,
    val specularTop: Color,
    val controlBorder: Color,
    val inkPrimary: Color,
    val inkSecondary: Color,
    val inkMuted: Color,
    val accent: Color,
    val ctaProminent: Color,
    val ctaInk: Color,
    val brandSlate: Color,
    val focusRing: Color,
) {
    companion object {
        val Dark =
            LiquidGlassPalette(
                isDark = true,
                shellSolid = Color(0xFF0E1118),
                shellScrim = Color(0xE60E1118),
                popoverScrim = Color(0xF0121620),
                backdropScrim = Color(0x90000000),
                panelTint = Color(0x8C0E1118),
                lensTint = Color(0xB80E1118),
                childBg = Color(0x11FFFFFF),
                childHover = Color(0x1CFFFFFF),
                rimBorder = Color(0x2EFFFFFF),
                specularTop = Color(0x42FFFFFF),
                controlBorder = Color(0x70FFFFFF),
                inkPrimary = Color(0xFFF5F6FA),
                inkSecondary = Color(0xFFC3C9D6),
                inkMuted = Color(0xFFA8B1C4),
                accent = Color(0xFFFF7A9A),
                ctaProminent = Color(0xFF8A223E),
                ctaInk = Color(0xFFFFFFFF),
                brandSlate = Color(0xFF3E485C),
                focusRing = Color(0xFF64D2FF),
            )

        val Light =
            LiquidGlassPalette(
                isDark = false,
                shellSolid = Color(0xFFEAEFF8),
                shellScrim = Color(0xEBF2F5FB),
                popoverScrim = Color(0xF5F6F8FD),
                backdropScrim = Color(0x90FFFFFF),
                panelTint = Color(0x9EF2F5FB),
                lensTint = Color(0xB8F2F5FB),
                childBg = Color(0x0E121826),
                childHover = Color(0x1A121826),
                rimBorder = Color(0x2E121826),
                specularTop = Color(0xE6FFFFFF),
                controlBorder = Color(0x85121826),
                inkPrimary = Color(0xFF121621),
                inkSecondary = Color(0xFF3A4254),
                inkMuted = Color(0xFF475063),
                accent = Color(0xFF8A223E),
                ctaProminent = Color(0xFF8A223E),
                ctaInk = Color(0xFFFFFFFF),
                brandSlate = Color(0xFF3E485C),
                focusRing = Color(0xFF0A4FC4),
            )

        fun forDarkTheme(darkTheme: Boolean): LiquidGlassPalette = if (darkTheme) Dark else Light
    }
}

val LocalLiquidGlassPalette = staticCompositionLocalOf { LiquidGlassPalette.Dark }

fun applyLiquidGlassScheme(
    base: ColorScheme,
    darkTheme: Boolean,
    pureBlack: Boolean,
): ColorScheme {
    val pal = LiquidGlassPalette.forDarkTheme(darkTheme)
    val baseBg = if (darkTheme && pureBlack) Color.Black else pal.shellSolid
    val childElevated = pal.childBg.compositeOver(baseBg)
    val childHigh = pal.childHover.compositeOver(baseBg)
    val subtleArtworkTint = lerp(pal.ctaProminent, base.primary, 0.18f)
    val primaryContainerBg =
        subtleArtworkTint
            .copy(alpha = if (darkTheme) 0.30f else 0.15f)
            .compositeOver(baseBg)
    val secondaryContainerBg =
        pal.ctaProminent
            .copy(alpha = if (darkTheme) 0.26f else 0.13f)
            .compositeOver(baseBg)

    return base.copy(
        primary = pal.accent,
        onPrimary = if (darkTheme) Color(0xFF19060B) else pal.ctaInk,
        primaryContainer = primaryContainerBg,
        onPrimaryContainer = pal.inkPrimary,
        secondary = pal.brandSlate,
        onSecondary = Color.White,
        secondaryContainer = secondaryContainerBg,
        onSecondaryContainer = pal.inkPrimary,
        tertiary = pal.accent,
        onTertiary = pal.ctaInk,
        tertiaryContainer = childHigh,
        onTertiaryContainer = pal.inkPrimary,
        background = baseBg,
        onBackground = pal.inkPrimary,
        surface = baseBg,
        onSurface = pal.inkPrimary,
        surfaceVariant = childElevated,
        onSurfaceVariant = pal.inkSecondary,
        surfaceTint = pal.accent,
        surfaceDim = baseBg,
        surfaceBright = childHigh,
        surfaceContainerLowest = baseBg,
        surfaceContainerLow = lerp(baseBg, childElevated, 0.55f),
        surfaceContainer = childElevated,
        surfaceContainerHigh = childHigh,
        surfaceContainerHighest = lerp(childElevated, childHigh, 0.75f),
        outline = pal.controlBorder.compositeOver(baseBg),
        outlineVariant = pal.rimBorder.compositeOver(baseBg),
    )
}
