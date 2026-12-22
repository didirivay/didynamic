# Didynamic Full Liquid Glass Multi-Platform Design Specification

Date: 2026-12-20
Canonical Root: `C:\Users\didi\Documents\didynamic`
Active UI Quality Filter: `antislop` mode `during` (session override)

## 1. Intent and Why

Didynamic unifies a native music streaming client (cloned from `MetrolistGroup/Metrolist` Kotlin Multiplatform) with an interactive Dynamic Island overlay and multi-agent AI Hub under one brand (**Didynamic**, Logo 4D). Today, Didynamic only ships a Windows bundle whose Dynamic Island uses an opaque `#000` fill while the bundled `Metrolist.exe` binary retains upstream Material 3 styling.

The owner wants **Didynamic** across **Windows Desktop, macOS, and Android** rebuilt with a **Full Liquid Glass** design system (`/swiftui-liquid-glass`) supporting **both Dark Liquid Glass and Light Liquid Glass modes**, so every surface feels cohesive, tactile, luminous, and unmistakably Didynamic across desktop and mobile.

## 2. Design Direction, Dials, and Purpose-Gate Ledger

- **Design Read**: Reading this as a multi-platform music player and Dynamic Island AI hub for everyday desktop and mobile listeners, in an optical Liquid Glass visual language anchored by Dark Steel Slate and Deep Burgundy Crimson, dial **ENERGY 2 / RHYTHM 2 / MOTION 2**.
- **Owner-Confirmed Rule Overrides (`antislop` R-37)**:
  - `R-10` (Glassmorphism dose cap) and `R-30` (Apple Liquid Glass visual language): Explicitly requested and confirmed by the owner ("full liquid glass" and "keduanya"). To prevent hierarchy flattening and nested-blur GPU lag, we strictly enforce the optical layering rule from `swiftui-liquid-glass`: real backdrop blur runs **only** on primary shell surfaces, floating navigation/dock bars, the Dynamic Island shell, and modal popovers. Nested child cards, track rows, and message bubbles use non-blurred translucent glass fills with directional top-left specular rims inside isolated optical containers.
- **One-Line Decision Reasons (`antislop` R-31)**:
  - **Palette (2 core neutrals + 1 brand accent, `R-29`)**: Anchors the entire product in Logo 4D's Dark Steel Slate (`#3E485C`) and Deep Burgundy Crimson (`#8A223E` / `#E04F70`) instead of generic purple (`#6750A4`) or blue-purple AI gradients (`R-01`).
  - **Typography**: System UI optical sans (`Segoe UI Variable Text` on Windows, `SF Pro` on macOS, `Roboto / Inter` on Android) with tabular numerals (`tnum`) for playback timestamps and token counters so digits never jitter during playback.
  - **Concentric Radius Hierarchy (`R-11`)**: Outer floating shells use `26px`, grouped content panels use `16px`, text fields use `12px`, and primary actions / active tab indicators use `999px` capsules (`outerRadius = innerRadius + padding`), avoiding all-pill monotony.
  - **Selective Elevation & Specular Rim (`R-12`, `R-13`)**: Only floating primary glass shells carry elevation shadow and a `1px` directional top-left specular highlight; list items and nested cards sit flat inside their container.
  - **Purposeful Motion (`R-19`, MOTION 2)**: Spring transitions (`cubic-bezier(0.22, 1, 0.36, 1)` / Compose `spring(dampingRatio = 0.78f, stiffness = 380f)`) are reserved for Dynamic Island expansion, active tab capsule morphing (`glassEffectID` equivalent), and `0.97` active press feedback, with full `@media (prefers-reduced-motion: reduce)` / OS animator-scale respect (`R-39`).

## 3. Verified Optical & Contrast Tokens (Dark Glass & Light Glass, `R-25` & `R-34`)

Both modes are first-class, user-toggleable, and verified against WCAG 2.2 AA (`>= 4.5:1` normal text, `>= 3.0:1` large text and non-text interactive boundaries):

| Token | Dark Liquid Glass | Light Liquid Glass | Purpose & Worst-Case Contrast |
|---|---|---|---|
| `--lg-shell-bg` | `rgba(14, 17, 24, 0.90)` (`#0E1118` scrim) | `rgba(242, 245, 251, 0.92)` (`#F2F5FB` scrim) | Primary frosted shell scrim guaranteeing legibility even over pure white/black wallpapers |
| `--lg-frost` | `blur(24px) saturate(165%)` | `blur(24px) saturate(160%)` | Primary shell, floating dock, and popover blur only (never nested) |
| `--lg-child-bg` | `rgba(255, 255, 255, 0.065)` | `rgba(18, 24, 38, 0.055)` | Non-blurred translucent fill for nested cards, chat bubbles, and list tiles |
| `--lg-rim-border` | `rgba(255, 255, 255, 0.18)` | `rgba(18, 24, 38, 0.18)` | Hairline glass edge + top-left specular inset highlight (`rgba(255, 255, 255, 0.90)` in light, `0.26` in dark) |
| `--lg-control-border` | `rgba(255, 255, 255, 0.44)` | `rgba(18, 24, 38, 0.52)` | Interactive button/input boundary meeting `>= 3.0:1` alpha-composited non-text contrast |
| `--lg-ink-primary` | `#F5F6FA` (`17.4:1` on `#0E1118`) | `#121621` (`15.2:1` on `#EAEFF8`) | Body copy, titles, active labels (PASS AA/AAA) |
| `--lg-ink-secondary` | `#C3C9D6` (`10.6:1` on `#161B26`) | `#3A4254` (`8.5:1` on `#EAEFF8`) | Artist names, secondary metadata (PASS AA) |
| `--lg-ink-muted` | `#A8B1C4` (`>= 4.9:1` even over white-backed scrim) | `#475063` (`>= 6.0:1` even over black-backed scrim) | Timestamps, helper captions (PASS AA) |
| `--lg-accent` | `#FF7A9A` (`>= 4.64:1` even over white-backed scrim & active pills) | `#8A223E` (`>= 5.8:1` even over black-backed scrim) | Logo 4D crimson accent for active progress, active glyph, and focus cues |
| `--lg-cta-prominent` | `#8A223E` fill + `#FFFFFF` ink (`7.9:1`) | `#8A223E` fill + `#FFFFFF` ink (`7.9:1`) | `.glassProminent` primary CTA capsule (PASS AA) |
| `--lg-focus-ring` | `#64D2FF` (`2px` solid, `>= 6.5:1`) | `#0A4FC4` (`2px` solid, `>= 5.1:1`) | High-contrast `:focus-visible` ring in both themes (`R-32`) |

Theme-toggle convention (`swiftui-liquid-glass` rule): Every theme selector across Dynamic Island Settings and the main Didynamic app uses explicit segmented mode buttons (`Dark Glass` / `Light Glass`, plus `System` in the full player) where the active pill marks the currently active mode.

## 4. Goals, Non-Goals, and Constraints

### Goals
1. Clone `MetrolistGroup/Metrolist` (`main` KMP branch) into `C:\Users\didi\Documents\didynamic\metrolist-kmp`, rebrand user-facing app names and launcher/window/tray icons to **Didynamic** (Logo 4D), and replace Material 3 surface styling with the shared **Liquid Glass Design System** (Dark & Light Glass).
2. Restyle the Windows **Dynamic Island** (`rust-island\ui\*`) and **Didynamic Setup GUI** (`didynamic_installer.rs`) to **Full Liquid Glass** (Dark & Light Glass) with synchronized theme state between the Desktop player and Dynamic Island.
3. Add a floating **Liquid Glass Dynamic Island Mini-Player** experience on Android (and Desktop KMP) that morphs smoothly between a compact floating glass capsule (artwork, live waveform/progress, play/pause) and the expanded player/lyrics sheet.
4. Create the native **macOS SwiftUI Dynamic Island** package (`C:\Users\didi\Documents\didynamic\macos-island`) using native iOS/macOS 26 SwiftUI Liquid Glass APIs (`GlassEffectContainer`, `.glassEffect`, `glassEffectID`, `.buttonStyle(.glass)` / `.glassProminent` with `#available(macOS 26, *)` `.ultraThinMaterial` fallback) paired to the KMP macOS player on `127.0.0.1:8765`, plus `.github/workflows/build-macos-dmg.yml` to build `Didynamic-macOS.dmg`.
5. Build and verify locally on this Windows machine:
   - `C:\Users\didi\Documents\didynamic\didynamic-installer-windows-x64-v0.1.0.exe` (and `dist\` copy) bundling the rebuilt Liquid Glass Windows Desktop player + Liquid Glass Rust Dynamic Island, installed and verified live on the user's Desktop.
   - `C:\Users\didi\Documents\didynamic\dist\didynamic-android-v0.1.0.apk` compiled locally with Android SDK 35/37 and JBR 25.

### Non-Goals and Anti-Goals
- Do **not** rewrite Metrolist's YouTube Music / InnerTube networking, SQLite database schema, Media3/ExoPlayer audio engine, or Rust ACP/API multi-agent backend logic.
- Do **not** stack `backdrop-filter` / `RenderEffect.createBlurEffect` on nested cards or scrolling list items (anti-goal: GPU scroll stutter and washed-out contrast).
- Do **not** break existing `~/.config/metrolist` user library data or zero-login DPAPI pairing.

### Constraints
- All source code, builds, and outputs MUST reside under `C:\Users\didi\Documents\didynamic`.
- Local build environment on Windows: `JAVA_HOME = C:\Program Files\Android\Android Studio\jbr` (OpenJDK 25.0.3), `ANDROID_HOME = C:\Users\didi\AppData\Local\Android\Sdk` (platforms 35 & 37, build-tools 36.0.0), portable Rust/MinGW in `C:\Users\didi\Documents\didynamic\.toolchains`, and `git`.
- macOS SwiftUI and `.dmg` artifacts cannot be compiled directly on Windows without Xcode/macOS SDKs; syntax/structure validation runs locally and compilation is wired into `.github/workflows/build-macos-dmg.yml`.

## 5. Architectural Approaches Considered

1. **Approach A (Selected): Unified KMP Compose Liquid Glass + Native Platform Islands (Rust/WebView2 on Windows, SwiftUI on macOS, Compose Floating Island on Android)**
   - Keeps native audio engines, offline cache, synced lyrics DB, Win32 click-through precision, 5 AI Agents on Windows, and true Apple SwiftUI `.glassEffect` on macOS while sharing one KMP Liquid Glass theme across Windows, macOS, and Android music apps.
   - Trade-off: Initial Gradle KMP dependency sync and compilation takes several minutes.
2. **Approach B (Rejected): Single Web/CSS Wrapper Across All Platforms**
   - Loses Android Media3 background playback, local caching, and native macOS SwiftUI `glassEffect`.
3. **Approach C (Rejected): Pure Compose Desktop Window for Windows/macOS Dynamic Island**
   - Loses Win32 pixel-accurate click-through hysteresis, existing 5-agent Rust ACP/DPAPI hub, and native SwiftUI Liquid Glass on macOS.

## 6. Component Architecture & Data Flow

### 6.1 `metrolist-kmp/` (Windows Desktop, macOS Desktop, & Android App)
- **Branding & Package Identity**:
  - Display name changed to `Didynamic` in `androidApp` (`strings.xml` / `build.gradle.kts` output name), `desktopApp` (`Main.kt` window title, tray tooltip, `packageName = "Didynamic"`), and icon assets replaced with Logo 4D (`didynamic.ico`, `logo.png`, Android `ic_launcher` foreground/background/monochrome).
  - **Builder Call (`androidApp` `applicationId`)**: Set Android `applicationId = "com.didynamic.music"` (while keeping Kotlin `namespace = "com.metrolist.android"` intact) and disable upstream's GitHub self-update check against `MetrolistGroup/Metrolist`, so `didynamic-android-v0.1.0.apk` installs cleanly side-by-side on any Android device without `INSTALL_FAILED_UPDATE_INCOMPATIBLE` signature conflicts.
  - Keep Desktop internal config paths (`~/.config/metrolist` and Kotlin package namespaces `com.metrolist.*`) intact so existing Desktop user libraries, cookies, SQLite caches, and zero-login DPAPI pairing continue working without data loss.
  - **Android Dynamic Island Scope**: Strictly the in-app Compose **Liquid Glass Dynamic Island Mini-Player** inside the Didynamic Android music app (morphing smoothly into the full Liquid Glass player/lyrics sheet), without requiring `SYSTEM_ALERT_WINDOW` system overlay permissions.
- **Shared Liquid Glass Design System (`shared/src/commonMain/kotlin/com/metrolist/shared/ui/theme/`)**:
  - `LiquidGlassTokens.kt`: Defines `LiquidGlassPalette` (`Dark` and `Light` token sets matching Section 3), concentric `Shapes.kt` (`26.dp`, `16.dp`, `12.dp`, `CircleShape`), and `LocalLiquidGlassColors`.
  - `LiquidGlassModifiers.kt`:
    - `Modifier.liquidGlassContainer()`: Groups sibling controls on a single compositing layer (`graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }` where appropriate).
    - `Modifier.liquidGlassSurface(shape, isPrimaryShell, interactive)`: Renders frosted translucent glass fill (with subtle ambient artwork tint refraction capped at `10%` alpha so WCAG AA text contrast never drops), directional top-left specular gradient stroke (`1.dp`), hairline bottom-right border, and spring press scale (`0.97f`) when `interactive = true`.
  - `CommonTheme.kt`: Defaults `DefaultThemeColor` to Logo 4D Crimson (`0xFF8A223E`) with Steel Slate neutral surfaces instead of Material 3 purple (`0xFF6750A4`); maps `MaterialExpressiveTheme` `ColorScheme` slots (`background`, `surface`, `surfaceContainer*`, `primary`, `onSurface`, `outline`) to the verified Dark/Light Liquid Glass tokens so every existing screen (`Home`, `Library`, `Search`, `Player`, `Lyrics`, `Settings`) automatically inherits Liquid Glass surfaces and contrast-safe ink.
  - **Floating Liquid Glass Navigation & Dynamic Island Mini-Player**:
    - `FloatingNavigationBar.kt` & `AdaptiveNavigationScaffold.kt`: Styled as a floating Liquid Glass dock with a spring-animated active capsule pill and translucent blurred backdrop scrim.
    - `MiniPlayer.kt` / `ExpressiveMiniPlayer.kt`: Restyled on Android and Desktop into a floating **Dynamic Island Liquid Glass capsule** (concentric rounded artwork, title/artist marquee, live play/pause & next glass pills, thin luminous crimson progress hairline, and smooth morphing expansion into the full Liquid Glass player sheet).
- **Cross-Process Theme Synchronization (Desktop <-> Dynamic Island)**:
  - `Metrolist` persists `themeMode` / `systemInDarkTheme` in `~/.config/metrolist/settings.properties`.
  - On Windows, `rust-island` reads `~/.config/metrolist/settings.properties` alongside `island-state.json` (`theme`: `"dark"` | `"light"`). Toggling `Dark Glass` / `Light Glass` in Dynamic Island updates both `island-state.json` and `settings.properties` (`themeMode`), and toggling Dark/Light in the Didynamic Desktop app is picked up by Dynamic Island's poller within `1.5s`.

### 6.2 `rust-island/` (Windows Dynamic Island WebView2 & Native Installer)
- **WebView2 Optical Liquid Glass (`ui/index.html`, `ui/styles.css`, `ui/app.js`)**:
  - Synchronous theme boot: `app.js` applies `document.documentElement.dataset.theme = savedTheme` (`"dark"` default, `"light"` supported) before first UI reveal.
  - **Builder Call (Win32 DWM Composition vs Optical Glass Scrim)**: Keep `DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_NONE` in `window.rs` (do **not** enable Win32 DWM `HRGN` blur-behind, which previously caused a visible rectangular backdrop box bug on Windows 11 and cannot anti-alias concave SVG notch ears). Instead, `.island-shell` renders an `82%` (dark) / `86%` (light) multi-layer optical glass scrim with subtle album-artwork ambient refraction (`<= 14%` opacity), directional top-left `inset` specular rim, outer hairline border, and real CSS `backdrop-filter: blur(24px) saturate(165%)` on internal floating docks, dropdown popovers, and modal cards over the refractive canvas, preserving 60fps spring expansion and `>= 4.5:1` WCAG AA text contrast everywhere.
  - `.bottom-dock`, `.ai-agent-tabs`, and `.settings-chip-row` act as `GlassEffectContainer` equivalents (`isolation: isolate`), with a measured spring-morphing active capsule indicator (`ResizeObserver` + `offsetLeft`/`offsetWidth`) and pointer-tracking radial highlight (`--lg-mx`, `--lg-my`) restricted strictly to interactive buttons/tabs.
  - Settings tab (`#tab-settings`): Adds a **GLASS THEME** segmented control (`Dark Glass` | `Light Glass`) above Screen Position, working live across all 5 views (Player, Lyrics, Search, AI Hub, Settings) and persistent notification popups.
  - Fallbacks: `@supports not (backdrop-filter: blur(1px))`, `@media (prefers-reduced-motion: reduce)`, and `@media (forced-colors: active)`.
- **Windows Packaging (`build-installer.ps1`)**:
  - Packages the newly built Liquid Glass `metrolist-kmp` Windows Desktop runtime (or updated `app\` runtime from `:desktopApp:createDistributable`) + rebuilt `rust-island` binaries + Logo 4D icons into `didynamic-installer-windows-x64-v0.1.0.exe`, installs it live onto the laptop, and verifies startup and pairing.

### 6.3 `macos-island/` & macOS `.dmg` Workflow
- **`macos-island/` (Swift Package for macOS 14+ with macOS 26 Native Liquid Glass)**:
  - `Package.swift` + `Sources/DidynamicMacIsland/`:
    - `DidynamicMacIslandApp.swift`: Borderless floating `NSPanel` anchored at the top-center notch / screen edge (4-edge configurable) with click-through outside the active glass pill.
    - `LiquidGlassModifiers.swift`: Wraps `#available(macOS 26, *)` native SwiftUI `GlassEffectContainer(spacing: 12)`, `.glassEffect(.regular.tint(brandCrimson.opacity(0.18)).interactive(), in: .rect(cornerRadius: ...))`, `.buttonStyle(.glass)` / `.buttonStyle(.glassProminent)`, and `glassEffectID(..., in: glassNamespace)`, with clean fallback to `.ultraThinMaterial` + specular stroke on macOS 14/15.
    - `IslandContentView.swift`, `MetrolistLocalClient.swift`, & `MacAgentClient.swift`: Connects to the bundled KMP macOS Didynamic app on `http://127.0.0.1:8765` (reading shared `~/.config/metrolist/settings.properties` pairing port and Dark/Light theme mode) for playback control, live synced lyrics, and song search. **Builder Call (macOS AI Hub)**: Implements direct native Swift `URLSession` + macOS Keychain API-key chat for the 5 AI providers (`Antigravity/Gemini`, `Claude`, `Codex`, `GPT`, `Hermes`) plus local `~/.gemini/antigravity` session reading directly in Swift, keeping `rust-island`'s Win32 crates untouched while delivering genuine 5-agent chat in `macos-island`.
- **`.github/workflows/build-macos-dmg.yml`**:
  - Runs on `macos-latest`, builds `:desktopApp:createReleaseDistributable` (or `packageDmg`) from `metrolist-kmp/`, builds `macos-island` (`swift build -c release`), bundles `DidynamicMacIsland.app` inside `Didynamic.app/Contents/Helpers/` so launching `Didynamic.app` starts both as one unified macOS app with Logo 4D `.icns`, and publishes `Didynamic-macOS-universal-v0.1.0.dmg`.

### 6.4 Builder Discretion (Left to Implementation Plan)
- Exact Gradle task selection for fastest reproducible Windows Desktop distributable (`createDistributable` vs `createReleaseDistributable` depending on ProGuard duration) and Android APK (`assembleDebug` vs locally signed `assembleRelease` so the user gets an immediately installable `.apk` on any Android phone).
- Exact helper breakdown of CSS/Kotlin/Swift files as long as file responsibilities remain clean and every `antislop` + `swiftui-liquid-glass` Delivery Gate item passes.
