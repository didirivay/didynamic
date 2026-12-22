package com.metrolist.shared.ui.theme

import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.unit.dp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class LiquidGlassThemeTest {
    private fun relativeLuminance(color: Color): Double {
        fun lin(c: Float): Double {
            val v = c.toDouble().coerceIn(0.0, 1.0)
            return if (v <= 0.03928) v / 12.92 else ((v + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * lin(color.red) + 0.7152 * lin(color.green) + 0.0722 * lin(color.blue)
    }

    private fun wcagContrast(fg: Color, bg: Color): Double {
        val effectiveFg = if (fg.alpha < 1f) fg.compositeOver(bg) else fg
        val l1 = relativeLuminance(effectiveFg)
        val l2 = relativeLuminance(bg)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }

    @Test
    fun darkAndLightLiquidGlassPalettesMeetWcag22Aa() {
        val dark = LiquidGlassPalette.Dark
        val darkShellOnWhite = dark.shellScrim.compositeOver(Color.White)
        val darkChildOnWhite = dark.childBg.compositeOver(darkShellOnWhite)
        assertTrue(wcagContrast(dark.inkPrimary, darkShellOnWhite) >= 4.5, "Dark inkPrimary must pass AA over white")
        assertTrue(wcagContrast(dark.inkSecondary, darkChildOnWhite) >= 4.5, "Dark inkSecondary must pass AA over white")
        assertTrue(wcagContrast(dark.inkMuted, darkChildOnWhite) >= 4.5, "Dark inkMuted must pass AA over white")
        assertTrue(wcagContrast(dark.accent, darkChildOnWhite) >= 4.5, "Dark accent must pass AA over white")
        assertTrue(wcagContrast(dark.controlBorder, dark.shellSolid) >= 3.0, "Dark controlBorder must pass 3:1")
        assertTrue(wcagContrast(dark.controlBorder, darkShellOnWhite) >= 3.0, "Dark controlBorder on scrim must pass 3:1")
        assertTrue(wcagContrast(dark.ctaInk, dark.ctaProminent) >= 4.5, "Dark CTA must pass AA")
        assertTrue(wcagContrast(dark.focusRing, darkShellOnWhite) >= 3.0, "Dark focusRing must pass 3:1")

        val light = LiquidGlassPalette.Light
        val lightShellOnBlack = light.shellScrim.compositeOver(Color.Black)
        val lightChildOnBlack = light.childBg.compositeOver(lightShellOnBlack)
        assertTrue(wcagContrast(light.inkPrimary, lightShellOnBlack) >= 4.5, "Light inkPrimary must pass AA over black")
        assertTrue(wcagContrast(light.inkSecondary, lightChildOnBlack) >= 4.5, "Light inkSecondary must pass AA over black")
        assertTrue(wcagContrast(light.inkMuted, lightChildOnBlack) >= 4.5, "Light inkMuted must pass AA over black")
        assertTrue(wcagContrast(light.accent, lightChildOnBlack) >= 4.5, "Light accent must pass AA over black")
        assertTrue(wcagContrast(light.controlBorder, light.shellSolid) >= 3.0, "Light controlBorder must pass 3:1")
        assertTrue(wcagContrast(light.controlBorder, lightShellOnBlack) >= 3.0, "Light controlBorder on scrim must pass 3:1")
        assertTrue(wcagContrast(light.ctaInk, light.ctaProminent) >= 4.5, "Light CTA must pass AA")
        assertTrue(wcagContrast(light.focusRing, lightShellOnBlack) >= 3.0, "Light focusRing must pass 3:1")
    }

    @Test
    fun playerGlassStaysReadableOverAnyArtwork() {
        for ((pal, artwork) in listOf(LiquidGlassPalette.Dark to Color.White, LiquidGlassPalette.Light to Color.Black)) {
            val panel = pal.panelTint.compositeOver(pal.backdropScrim.compositeOver(artwork))
            val lens = pal.lensTint.compositeOver(artwork)
            for (ink in listOf(pal.inkPrimary, pal.inkSecondary, pal.inkMuted)) {
                assertTrue(wcagContrast(ink, panel) >= 4.5, "Panel text must pass AA, isDark=${pal.isDark}")
            }
            for (ink in listOf(pal.inkPrimary, pal.inkSecondary)) {
                assertTrue(wcagContrast(ink, lens) >= 4.5, "Player bar text must pass AA, isDark=${pal.isDark}")
            }
            assertTrue(wcagContrast(pal.accent, lens) >= 3.0, "Player progress must pass 3:1, isDark=${pal.isDark}")
        }
    }

    @Test
    fun defaultSeedAndConcentricRadiiFollowDidynamicLogo4dSpec() {
        assertEquals(Color(0xFF8A223E), DefaultThemeColor)
        assertEquals(26.dp, LiquidGlassShapes.OuterShellCorner)
        assertEquals(16.dp, LiquidGlassShapes.CardCorner)
        assertEquals(12.dp, LiquidGlassShapes.ControlCorner)
        assertTrue(LiquidGlassShapes.OuterShellCorner > LiquidGlassShapes.CardCorner)
        assertTrue(LiquidGlassShapes.CardCorner > LiquidGlassShapes.ControlCorner)
    }

    @Test
    fun applyLiquidGlassSchemeMapsDarkAndLightSurfaceHierarchy() {
        val darkMapped = applyLiquidGlassScheme(darkColorScheme(), darkTheme = true, pureBlack = false)
        assertEquals(LiquidGlassPalette.Dark.shellSolid, darkMapped.background)
        assertEquals(LiquidGlassPalette.Dark.inkPrimary, darkMapped.onSurface)
        assertEquals(LiquidGlassPalette.Dark.accent, darkMapped.primary)

        val lightMapped = applyLiquidGlassScheme(lightColorScheme(), darkTheme = false, pureBlack = false)
        assertEquals(LiquidGlassPalette.Light.shellSolid, lightMapped.background)
        assertEquals(LiquidGlassPalette.Light.inkPrimary, lightMapped.onSurface)
        assertEquals(LiquidGlassPalette.Light.accent, lightMapped.primary)
    }
}
