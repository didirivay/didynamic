# Didynamic Full Liquid Glass Multi-Platform Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Transform Didynamic across Windows Desktop, Android, and macOS into a unified Full Liquid Glass application (supporting both Dark Liquid Glass and Light Liquid Glass modes) branded with Logo 4D, bundling the cloned and re-themed Metrolist Kotlin Multiplatform app alongside platform-native Dynamic Islands.

**Architecture:** We restyle the Windows Rust/WebView2 Dynamic Island (`rust-island/`) using optical Liquid Glass layers (`isolation: isolate` containers, specular top-left inset rims, non-blurred child cards, interactive pointer highlights, spring-morphing dock capsules, and Dark/Light theme sync via `~/.config/metrolist/settings.properties`). We clone `MetrolistGroup/Metrolist` (`main`) into `metrolist-kmp/`, implement a shared Compose Multiplatform `LiquidGlassTokens` + `LiquidGlassModifiers` layer with a floating Dynamic Island Liquid Glass Mini-Player, compile both the Windows Desktop distribution and `didynamic-android-v0.1.0.apk` locally, author the native SwiftUI macOS 26 Liquid Glass Dynamic Island (`macos-island/`) + GitHub Actions `.dmg` workflow, and repack the single-file Windows x64 installer.

**Tech Stack:** Rust (`tao`, `wry`/WebView2, `windows-rs`), HTML/CSS/JS Optical Liquid Glass, Kotlin Multiplatform & Compose Multiplatform (JBR OpenJDK 25, Android SDK 35/37), Swift 6 / SwiftUI (`GlassEffectContainer`, `.glassEffect`), GitHub Actions (`macos-latest`).

**Spec:** `C:\Users\didi\Documents\didynamic\docs\superpowers\specs\2026-12-20-didynamic-liquid-glass-multiplatform-design.md`

## Global Constraints

- Canonical directory for all source, builds, and artifacts: `C:\Users\didi\Documents\didynamic`.
- Forbidden character in all UI copy and user-facing text (`antislop` R-02): em dash (`\u{2014}`).
- Brand palette (`antislop` R-29): Dark Steel Slate (`#3E485C`) + Deep Burgundy Crimson (`#8A223E` light / `#E04F70` dark), Logo 4D (`didynamic.ico` / `logo.png`).
- Both `dark` and `light` Liquid Glass themes MUST meet WCAG 2.2 AA (`>= 4.5:1` normal text, `>= 3.0:1` large text and interactive component boundaries, `R-25` & `R-34`).
- Real backdrop blur (`backdrop-filter` / `.glassEffect`) applies only to primary shells, floating docks, and popovers; nested child cards/rows use non-blurred translucent specular fills (`swiftui-liquid-glass` rule).
- Windows Dynamic Island MUST keep `DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_NONE` in `window.rs` to prevent the Windows 11 rectangular DWM backdrop artifact.
- Android APK MUST use `applicationId = "com.didynamic.music"` (keeping Kotlin `namespace = "com.metrolist.android"` intact) and disable upstream GitHub self-update prompts.

## Review Focus

1. Corrupt or unrecognized `"theme"` string in `island-state.json` or `~/.config/metrolist/settings.properties` (e.g. `"neon"` or empty): must normalize deterministically to `"dark"` without panic or FOUC.
2. Theme toggle synchronization loop between `rust-island` and Desktop `settings.properties`: writing `darkMode` / `systemInDarkTheme` from Dynamic Island must preserve all unrelated keys (`remoteApiPort`, `playerConfigRemoteJson`, cookies) and must not oscillate between poll ticks.
3. Light Liquid Glass contrast over bright album art or light desktop backgrounds: badge text, timestamps, and control borders in `data-theme="light"` and Compose Light Glass must stay `>= 4.5:1` (text) and `>= 3.0:1` (borders) even when ambient artwork tint is active.
4. `ResizeObserver` / hidden-tab measurement on the morphing dock indicator pill: when the island is collapsed (`46px` pill), `offsetWidth` of dock tabs is `0` or hidden; expanding must re-measure cleanly without pinning the indicator pill at `width: 0px`.
5. Packaging format transition from GraalVM single-binary `Metrolist.exe` to Gradle Compose Desktop `:desktopApp:createDistributable` directory layout: `Didynamic.exe`, `didynamic_installer.rs`, and `metrolist-island-sync.exe` must locate and launch the rebuilt Desktop `.exe` (`Didynamic.exe` / `Metrolist.exe` inside `app\`) seamlessly while keeping 1 system tray icon and Logo 4D on taskbar and tray.

---

### Task 1: Windows Dynamic Island Dark & Light Liquid Glass + Theme Sync (`rust-island/`)

**Files:**
- Modify: `C:\Users\didi\Documents\didynamic\rust-island\src\metrolist_pair.rs`
- Modify: `C:\Users\didi\Documents\didynamic\rust-island\src\window.rs`
- Modify: `C:\Users\didi\Documents\didynamic\rust-island\src\main.rs`
- Modify: `C:\Users\didi\Documents\didynamic\rust-island\ui\index.html`
- Modify: `C:\Users\didi\Documents\didynamic\rust-island\ui\styles.css`
- Modify: `C:\Users\didi\Documents\didynamic\rust-island\ui\app.js`
- Modify: `C:\Users\didi\Documents\didynamic\rust-island\src\bin\didynamic_installer.rs`

**Interfaces:**
- Produces:
  - `metrolist_pair::normalize_glass_theme(raw: &str) -> &'static str` (`"light"` iff case-insensitive `"light"` or `"off"`/`"false"`, else `"dark"`)
  - `metrolist_pair::read_metrolist_glass_theme(settings_path: &Path) -> Option<&'static str>`
  - `metrolist_pair::write_metrolist_glass_theme(settings_path: &Path, theme: &str) -> Result<(), String>`
  - IPC command `{"cmd": "set_theme", "theme": "dark" | "light"}` and backend push `{"type": "layout", "edge": ..., "style": ..., "rim": ..., "theme": "dark" | "light"}`

- [ ] **Step 1: Write failing Rust unit tests for Liquid Glass optical tokens, WCAG AA Dark & Light contrast ratios, and `settings.properties` theme sync**
  Add `test_liquid_glass_dark_and_light_wcag_contrast_and_fallbacks` in `src/window.rs` (computing exact WCAG 2.x relative luminance ratios from the Spec Section 3 hex tokens in `styles.css`, asserting `data-theme="light"`, `isolation: isolate`, `--lg-mx`, `@supports not (backdrop-filter: blur(1px))`, `@media (forced-colors: active)`, `#btn-theme-dark`, `#btn-theme-light`, and no `\u{2014}`) and `test_glass_theme_roundtrip_preserves_existing_settings` in `src/metrolist_pair.rs` (testing corrupt theme normalization to `"dark"` and preservation of `remoteApiPort` + `playerConfigRemoteJson`).

- [ ] **Step 2: Run `cargo test --lib` to verify RED failure**
  Run: `cargo test --lib --manifest-path C:\Users\didi\Documents\didynamic\rust-island\Cargo.toml`
  Expected: FAIL (missing functions / missing Liquid Glass tokens and theme buttons).

- [ ] **Step 3: Implement `normalize_glass_theme`, `read_metrolist_glass_theme`, and `write_metrolist_glass_theme` in `src/metrolist_pair.rs` and wire `theme` state & IPC in `src/main.rs`**
  Sync `"theme"` (`"dark"` | `"light"`) in `island-state.json` and `darkMode` (`ON` / `OFF`) + `systemInDarkTheme` (`true` / `false`) in `~/.config/metrolist/settings.properties` with change detection so Worker 1 pushes layout updates only when the resolved theme actually changes.

- [ ] **Step 4: Implement Full Liquid Glass (Dark & Light) in `ui/index.html`, `ui/styles.css`, `ui/app.js`, and Setup palette in `src/bin/didynamic_installer.rs`**
  Add `#btn-theme-dark` (`Dark Glass`) and `#btn-theme-light` (`Light Glass`) in `#tab-settings`, synchronous `document.documentElement.dataset.theme` initialization, Spec Section 3 CSS custom properties for `:root` (`dark`) and `:root[data-theme="light"]`, `isolation: isolate` on `.bottom-dock`, `.ai-agent-tabs`, and `.settings-chip-row`, `ResizeObserver` morphing `#dock-active-pill` (re-measured on expansion so width is never `0px`), pointer-tracking `--lg-mx`/`--lg-my` on interactive buttons/tabs only, and full `@supports` / `prefers-reduced-motion` / `forced-colors` fallbacks.

- [ ] **Step 5: Run `cargo test --lib` + Node VM UI behavioral test suite to verify GREEN**
  Run: `cargo test --lib --manifest-path C:\Users\didi\Documents\didynamic\rust-island\Cargo.toml` and Node VM test verifying `data-theme` toggle, `set_theme` IPC, and `ResizeObserver` re-measure on expand.
  Expected: All unit tests PASS (`0` warnings) and `ALL_LIQUID_GLASS_UI_TESTS_PASSED`.

---

### Task 2: Clone `MetrolistGroup/Metrolist` KMP (`metrolist-kmp/`) & Shared Liquid Glass Design System

**Files:**
- Clone into: `C:\Users\didi\Documents\didynamic\metrolist-kmp`
- Create: `C:\Users\didi\Documents\didynamic\metrolist-kmp\local.properties`
- Create: `C:\Users\didi\Documents\didynamic\metrolist-kmp\shared\src\commonMain\kotlin\com\metrolist\shared\ui\theme\LiquidGlassTokens.kt`
- Create: `C:\Users\didi\Documents\didynamic\metrolist-kmp\shared\src\commonMain\kotlin\com\metrolist\shared\ui\theme\LiquidGlassModifiers.kt`
- Create: `C:\Users\didi\Documents\didynamic\metrolist-kmp\shared\src\commonTest\kotlin\com\metrolist\shared\ui\theme\LiquidGlassThemeTest.kt`
- Modify: `CommonTheme.kt`, `Shapes.kt`, `FloatingNavigationBar.kt`, `AdaptiveNavigationScaffold.kt`, `MiniPlayer.kt`, `ExpressiveMiniPlayer.kt`, `NavigationPopupContainer.kt`
- Modify: `desktopApp` & `androidApp` branding (`Didynamic`, `applicationId = "com.didynamic.music"`, Logo 4D icons, self-updater check disabled)

**Interfaces:**
- Produces:
  - `LiquidGlassPalette` (`Dark` and `Light` instances matching Spec Section 3 hex tokens)
  - `applyLiquidGlassScheme(base: ColorScheme, darkTheme: Boolean, pureBlack: Boolean): ColorScheme`
  - `Modifier.liquidGlassContainer()` and `Modifier.liquidGlassSurface(shape: Shape, isPrimaryShell: Boolean = false, interactive: Boolean = false)`

- [ ] **Step 1: Shallow-clone `MetrolistGroup/Metrolist` (`main`) into `metrolist-kmp/` and write `local.properties` + failing `LiquidGlassThemeTest.kt`**
  Assert WCAG 2.2 AA contrast ratios `>= 4.5` on all `LiquidGlassPalette.Dark` and `LiquidGlassPalette.Light` text/surface pairs, `>= 3.0` on `controlBorder`, Logo 4D crimson primary accent (`0xFF8A223E` / `0xFFE04F70`), and concentric shape hierarchy (`26 > 16 > 12`).

- [ ] **Step 2: Run `:shared:desktopTest` (or `:shared:jvmTest`) to verify RED failure**
  Run Gradle with `JAVA_HOME=C:\Program Files\Android\Android Studio\jbr` and `ANDROID_HOME=C:\Users\didi\AppData\Local\Android\Sdk`.
  Expected: FAIL (`Unresolved reference: LiquidGlassPalette`).

- [ ] **Step 3: Implement `LiquidGlassTokens.kt`, `LiquidGlassModifiers.kt`, `CommonTheme.kt` integration, Liquid Glass `FloatingNavigationBar` + Dynamic Island `MiniPlayer` / `ExpressiveMiniPlayer`, and `Didynamic` Logo 4D rebranding across `desktopApp` & `androidApp`**
  Wire `applyLiquidGlassScheme` into `MetrolistTheme`, style `FloatingNavigationBar` and `MiniPlayer`/`ExpressiveMiniPlayer` as floating refractive Liquid Glass Dynamic Island surfaces with spring press/expand motion, set `applicationId = "com.didynamic.music"` in `androidApp/build.gradle.kts`, update app display names to `Didynamic`, disable upstream GitHub release update prompts, and replace launcher/window/tray icons with Logo 4D.

- [ ] **Step 4: Run `:shared` tests to verify GREEN**
  Expected: `LiquidGlassThemeTest` PASS with 0 errors.

---

### Task 3: Compile & Verify Liquid Glass Windows Desktop Distribution and Android APK

**Files:**
- Build outputs from `C:\Users\didi\Documents\didynamic\metrolist-kmp`:
  - Windows Desktop runtime staged into `C:\Users\didi\Documents\didynamic\app\`
  - Android APK copied to `C:\Users\didi\Documents\didynamic\dist\didynamic-android-v0.1.0.apk` and `C:\Users\didi\Documents\didynamic\didynamic-android-v0.1.0.apk`
- Modify if executable name inside `app\` changes: `rust-island/src/main.rs`, `rust-island/src/smtc_audio.rs`, `rust-island/src/bin/didynamic.rs`, `island-sync/src/*` (or keep `app\Metrolist.exe` executable filename with `Didynamic` window title & Logo 4D PE icon so every process watcher, SMTC filter, WASAPI audio peak meter, and supervisor works with zero regression!).

**Interfaces:**
- Consumes: Task 2 `metrolist-kmp` modules.
- Produces: Verified Windows Desktop Liquid Glass app in `C:\Users\didi\Documents\didynamic\app\` (`Metrolist.exe` launcher binary displaying `Didynamic` window & Logo 4D) and signed `didynamic-android-v0.1.0.apk` (`com.didynamic.music`).

- [ ] **Step 1: Build Android APK (`:androidApp:assembleRelease` signed with local keystore, or signed universal APK) and verify with `aapt2` & `apksigner`**
  Run Gradle `:androidApp:assembleRelease` (configuring local signing keystore in `metrolist-kmp/keystore/didynamic-release.jks` if needed), copy APK to `dist\didynamic-android-v0.1.0.apk` and root `didynamic-android-v0.1.0.apk`, and verify `aapt2 dump badging` (`package: name='com.didynamic.music'`, `application-label:'Didynamic'`) + `apksigner verify`.
  Expected: Exit 0, signed installable APK verified.

- [ ] **Step 2: Build Windows Desktop KMP distribution (`:desktopApp:createDistributable`) and stage into `C:\Users\didi\Documents\didynamic\app\`**
  Ensure executable inside `app\` keeps `Metrolist.exe` filename (or alias) with `Didynamic` window title and Logo 4D PE icon so SMTC/WASAPI/supervisor compatibility is 100% preserved; verify headful boot responds HTTP `200` on `http://127.0.0.1:8765` and renders Liquid Glass UI.
  Expected: Exit 0, live HTTP 200 and window verified.

---

### Task 4: Native macOS SwiftUI Liquid Glass Dynamic Island (`macos-island/`) & Unified `.dmg` CI Workflow

**Files:**
- Create: `C:\Users\didi\Documents\didynamic\macos-island\Package.swift`
- Create: `C:\Users\didi\Documents\didynamic\macos-island\Sources\DidynamicMacIsland\LiquidGlassDesign.swift`
- Create: `C:\Users\didi\Documents\didynamic\macos-island\Sources\DidynamicMacIsland\MetrolistLocalClient.swift`
- Create: `C:\Users\didi\Documents\didynamic\macos-island\Sources\DidynamicMacIsland\MacAgentClient.swift`
- Create: `C:\Users\didi\Documents\didynamic\macos-island\Sources\DidynamicMacIsland\IslandContentView.swift`
- Create: `C:\Users\didi\Documents\didynamic\macos-island\Sources\DidynamicMacIsland\DidynamicMacIslandApp.swift`
- Create: `C:\Users\didi\Documents\didynamic\macos-island\Tests\DidynamicMacIslandTests\LiquidGlassContractTests.swift`
- Create: `C:\Users\didi\Documents\didynamic\.github\workflows\build-macos-dmg.yml`

**Interfaces:**
- Consumes: Shared `~/.config/metrolist/settings.properties` (`remoteApiPort`, `darkMode`) and Spec Section 3 Dark/Light Liquid Glass tokens.
- Produces: Complete SwiftPM macOS target using `#available(macOS 26, *)` `GlassEffectContainer`, `.glassEffect(...interactive())`, `glassEffectID`, `.buttonStyle(.glass)` / `.glassProminent`, `.ultraThinMaterial` fallback, 5-agent Keychain + `URLSession` chat, and `.github/workflows/build-macos-dmg.yml` building `Didynamic-macOS-universal-v0.1.0.dmg`.

- [ ] **Step 1: Write SwiftUI Liquid Glass contract validator test (`rust-island` integration test or Node/PowerShell contract test) first (RED)**
  Assert `macos-island` sources & workflow exist, enforce `#available(macOS 26, *)` with `.ultraThinMaterial` fallback, `GlassEffectContainer`, `glassEffectID` with `@Namespace`, `.buttonStyle(.glass)` & `.buttonStyle(.glassProminent)`, Dark & Light token parity with Spec Section 3, balanced braces, and zero em-dashes.

- [ ] **Step 2: Run contract validator to verify RED failure**
  Expected: FAIL (`macos-island/Package.swift` missing).

- [ ] **Step 3: Implement `macos-island/` SwiftUI package and `.github/workflows/build-macos-dmg.yml`**
  Follow `swiftui-liquid-glass/SKILL.md` modifier ordering (`.glassEffect` applied after layout/appearance modifiers, `.interactive()` only on tappable/focusable controls) and wire unified `.dmg` packaging of `:desktopApp:packageDmg` + `DidynamicMacIsland` + Logo 4D `.icns`.

- [ ] **Step 4: Run contract validator to verify GREEN**
  Expected: PASS.

---

### Task 5: Repack Unified Windows Installer, Visual Verification Gate (Dark & Light Modes), Final Code Review & Delivery Gate

**Files:**
- Modify: `C:\Users\didi\Documents\didynamic\build-installer.ps1`

**Interfaces:**
- Consumes: Task 1 `rust-island`, Task 3 `app\`, Logo 4D `didynamic.ico`.
- Produces: Verified `C:\Users\didi\Documents\didynamic\didynamic-installer-windows-x64-v0.1.0.exe` (and `dist\` copy), installed live on Desktop, plus visual screenshots in both Dark Glass and Light Glass modes.

- [ ] **Step 1: Update `build-installer.ps1` for the rebuilt `app\` directory layout, run full release build + `--verify` + `--test-gui-install`, and install live onto Desktop**
  Expected: `35+` Rust unit tests PASS, `VERIFY_OK`, `GUI_INSTALL_TEST_OK`, `INSTALL_OK`, and live Desktop processes running with 1 tray icon and Logo 4D.

- [ ] **Step 2: Run `swiftui-liquid-glass` Visual Verification Gate in both Dark Glass and Light Glass modes**
  Render the built Dynamic Island UI bundle in a real browser at desktop width in both `data-theme="dark"` and `data-theme="light"`, capture screenshots, and inspect with `read_file` vision analysis to confirm contrast, badge legibility, active morphing capsule, and theme-toggle consistency.

- [ ] **Step 3: Dispatch fresh final code-review subagent (`requesting-code-review`) and execute full `antislop` Delivery Gate**
  Fix any Critical/Important findings via RED -> GREEN TDD, record any rulings/minors, and output the complete evidence-backed Delivery Gate report.
