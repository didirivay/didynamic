import SwiftUI

public enum IslandDockTab: String, CaseIterable, Identifiable, Sendable {
    case player
    case lyrics
    case explore
    case agents
    case settings

    public var id: String { rawValue }

    public var symbolName: String {
        switch self {
        case .player: return "music.note"
        case .lyrics: return "quote.bubble"
        case .explore: return "magnifyingglass"
        case .agents: return "sparkles"
        case .settings: return "gearshape"
        }
    }

    public var title: String {
        switch self {
        case .player: return "Player"
        case .lyrics: return "Lyrics"
        case .explore: return "Explore"
        case .agents: return "AI Hub"
        case .settings: return "Settings"
        }
    }
}

@MainActor
public final class IslandViewModel: ObservableObject {
    @Published public var expanded: Bool = false
    @Published public var activeTab: IslandDockTab = .player
    @Published public var screenEdge: IslandScreenEdge = .top
    @Published public var nowPlaying: NowPlayingSnapshot = .idle
    @Published public var lyrics: [SyncedLyricLine] = []
    @Published public var searchQuery: String = ""
    @Published public var searchResults: [TrackSummary] = []
    @Published public var selectedAgent: MacAgentProvider = .antigravity
    @Published public var apiKeyInput: String = ""
    @Published public var chatDraft: String = ""
    @Published public var chatByProvider: [MacAgentProvider: [AgentChatMessage]] = [:]
    @Published public var agentBusy: Bool = false
    @Published public var statusBanner: String = ""

    private let metrolistClient = MetrolistLocalClient()
    private let agentClient = MacAgentClient()
    private var lastLyricKey: String = ""

    public init() {}

    public func pollNowPlaying() async {
        let snap = await metrolistClient.fetchNowPlaying()
        nowPlaying = snap
        let key = "\(snap.title)|\(snap.artist)"
        if snap.available && key != lastLyricKey {
            lastLyricKey = key
            lyrics = await metrolistClient.fetchSyncedLyrics(title: snap.title, artist: snap.artist)
        }
    }

    public func playback(_ action: String) {
        Task {
            await metrolistClient.sendPlaybackCommand(action)
            await pollNowPlaying()
        }
    }

    public func performSearch() {
        let q = searchQuery
        Task {
            searchResults = await metrolistClient.searchSongs(query: q)
        }
    }

    public func playTrack(_ track: TrackSummary) {
        Task {
            await metrolistClient.playSong(videoId: track.id)
            await pollNowPlaying()
        }
    }

    public func hasStoredKey(for provider: MacAgentProvider) -> Bool {
        guard let k = MacKeychainStore.readKey(for: provider) else { return false }
        return !k.isEmpty
    }

    public func connectApiKey() {
        let trimmed = apiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        do {
            try MacKeychainStore.saveKey(trimmed, for: selectedAgent)
            apiKeyInput = ""
            statusBanner = "Connected \(selectedAgent.displayName) in macOS Keychain."
        } catch {
            statusBanner = "Failed to store API Key in Keychain."
        }
    }

    public func sendChatPrompt() {
        let prompt = chatDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !prompt.isEmpty, !agentBusy else { return }
        let provider = selectedAgent
        chatDraft = ""
        var current = chatByProvider[provider] ?? []
        let historyBefore = current
        current.append(AgentChatMessage(role: "user", text: prompt))
        chatByProvider[provider] = current
        agentBusy = true

        Task {
            defer { agentBusy = false }
            do {
                let reply = try await agentClient.sendMessage(
                    provider: provider,
                    history: historyBefore,
                    prompt: prompt
                )
                var updated = chatByProvider[provider] ?? []
                updated.append(AgentChatMessage(role: "assistant", text: reply))
                chatByProvider[provider] = updated
            } catch {
                statusBanner = error.localizedDescription
            }
        }
    }
}

public struct IslandContentView: View {
    @ObservedObject var model: IslandViewModel
    var onEdgeChanged: (IslandScreenEdge) -> Void

    @Namespace private var indicatorNamespace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(model: IslandViewModel, onEdgeChanged: @escaping (IslandScreenEdge) -> Void = { _ in }) {
        self.model = model
        self.onEdgeChanged = onEdgeChanged
    }

    public var body: some View {
        let pal = IslandPalette.black
        let anim: Animation? = reduceMotion ? nil : .spring(response: 0.34, dampingFraction: 0.80)

        Group {
            if model.expanded {
                expandedBody(palette: pal)
                    .frame(width: 540, height: 360)
                    .didynamicIslandShell(palette: pal)
            } else {
                compactCapsule(palette: pal)
                    .frame(width: 288, height: 38)
                    .didynamicIslandShell(palette: pal, cornerRadius: 19)
            }
        }
        .animation(anim, value: model.expanded)
        .animation(anim, value: model.activeTab)
        .onChange(of: model.expanded) { _, _ in
            onEdgeChanged(model.screenEdge)
        }
    }

    private func compactCapsule(palette: IslandPalette) -> some View {
        Button {
            model.expanded = true
        } label: {
            HStack(spacing: 10) {
                Circle()
                    .fill(palette.brandCrimson)
                    .frame(width: 22, height: 22)
                    .overlay(
                        Image(systemName: model.nowPlaying.playing ? "waveform" : "music.note")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(palette.ctaInk)
                    )

                VStack(alignment: .leading, spacing: 1) {
                    Text(model.nowPlaying.title)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(palette.inkPrimary)
                        .lineLimit(1)
                    Text(model.nowPlaying.artist)
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(palette.inkSecondary)
                        .lineLimit(1)
                }

                Spacer(minLength: 6)

                if model.agentBusy {
                    ProgressView()
                        .controlSize(.small)
                }

                Image(systemName: model.nowPlaying.playing ? "pause.fill" : "play.fill")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(palette.accent)
            }
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Expand Didynamic Island")
    }

    private func expandedBody(palette: IslandPalette) -> some View {
        VStack(spacing: 10) {
            Group {
                switch model.activeTab {
                case .player:
                    playerTab(palette: palette)
                case .lyrics:
                    lyricsTab(palette: palette)
                case .explore:
                    exploreTab(palette: palette)
                case .agents:
                    agentsTab(palette: palette)
                case .settings:
                    settingsTab(palette: palette)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            bottomDock(palette: palette)
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .padding(.bottom, 10)
    }

    private func playerTab(palette: IslandPalette) -> some View {
        VStack(spacing: 14) {
            HStack(spacing: 14) {
                RoundedRectangle(cornerRadius: IslandPalette.cardRadius, style: .continuous)
                    .fill(
                        LinearGradient(
                            colors: [palette.brandSlate, palette.brandCrimson],
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        )
                    )
                    .frame(width: 84, height: 84)
                    .overlay(
                        Image(systemName: "music.quarternote.3")
                            .font(.system(size: 28, weight: .semibold))
                            .foregroundStyle(palette.ctaInk)
                    )

                VStack(alignment: .leading, spacing: 4) {
                    Text(model.nowPlaying.title)
                        .font(.system(size: 17, weight: .bold))
                        .foregroundStyle(palette.inkPrimary)
                        .lineLimit(1)
                    Text(model.nowPlaying.artist)
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(palette.inkSecondary)
                        .lineLimit(1)

                    ProgressView(
                        value: model.nowPlaying.durationMs > 0
                            ? Double(model.nowPlaying.positionMs) / Double(model.nowPlaying.durationMs)
                            : 0.0
                    )
                    .tint(palette.accent)
                    .padding(.top, 6)
                }
            }
            .padding(12)
            .didynamicCardSurface(palette: palette)

            Group {
                HStack(spacing: 14) {
                    Button {
                        model.playback("previous")
                    } label: {
                        Image(systemName: "backward.fill")
                    }
                    .didynamicIslandButton(prominent: false)
                    .accessibilityLabel("Previous track")

                    Button {
                        model.playback("toggle")
                    } label: {
                        Label(
                            model.nowPlaying.playing ? "Pause" : "Play",
                            systemImage: model.nowPlaying.playing ? "pause.fill" : "play.fill"
                        )
                    }
                    .tint(palette.brandCrimson)
                    .didynamicIslandButton(prominent: true)

                    Button {
                        model.playback("next")
                    } label: {
                        Image(systemName: "forward.fill")
                    }
                    .didynamicIslandButton(prominent: false)
                    .accessibilityLabel("Next track")
                }
            }
        }
    }

    private func lyricsTab(palette: IslandPalette) -> some View {
        ScrollView {
            if model.lyrics.isEmpty {
                Text("Play a song in Didynamic to view time-synced lyrics.")
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(palette.inkMuted)
                    .padding(.top, 36)
            } else {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(model.lyrics) { line in
                        let isCurrent = line.timeMs <= model.nowPlaying.positionMs
                        Text(line.text)
                            .font(.system(size: isCurrent ? 15 : 13, weight: isCurrent ? .bold : .medium))
                            .foregroundStyle(isCurrent ? palette.inkPrimary : palette.inkMuted)
                    }
                }
                .padding(10)
            }
        }
        .didynamicCardSurface(palette: palette)
    }

    private func exploreTab(palette: IslandPalette) -> some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                TextField("Search songs or artists...", text: $model.searchQuery)
                    .textFieldStyle(.plain)
                    .foregroundStyle(palette.inkPrimary)
                    .onSubmit { model.performSearch() }

                Button("Search") {
                    model.performSearch()
                }
                .tint(palette.brandCrimson)
                .didynamicIslandButton(prominent: true)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .didynamicCardSurface(palette: palette, cornerRadius: IslandPalette.controlRadius)

            ScrollView {
                LazyVStack(spacing: 6) {
                    ForEach(model.searchResults) { track in
                        Button {
                            model.playTrack(track)
                        } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(track.title)
                                        .font(.system(size: 12.5, weight: .semibold))
                                        .foregroundStyle(palette.inkPrimary)
                                    Text(track.artist)
                                        .font(.system(size: 11))
                                        .foregroundStyle(palette.inkSecondary)
                                }
                                Spacer()
                                Image(systemName: "play.circle.fill")
                                    .foregroundStyle(palette.accent)
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .didynamicCardSurface(palette: palette, cornerRadius: IslandPalette.controlRadius)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    private func agentsTab(palette: IslandPalette) -> some View {
        VStack(spacing: 8) {
            Group {
                HStack(spacing: 6) {
                    ForEach(MacAgentProvider.allCases) { provider in
                        let selected = model.selectedAgent == provider
                        Button {
                            model.selectedAgent = provider
                        } label: {
                            Text(provider.displayName)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(selected ? palette.accent : palette.inkSecondary)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 4)
                                .background {
                                    if selected {
                                        Color.clear
                                            .didynamicActiveCapsule(
                                                palette: palette,
                                                morphID: "active-agent-pill",
                                                in: indicatorNamespace
                                            )
                                    }
                                }
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(3)
                .didynamicCardSurface(palette: palette, cornerRadius: 999)
            }

            if !model.hasStoredKey(for: model.selectedAgent) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Connect \(model.selectedAgent.displayName) via macOS Keychain")
                        .font(.system(size: 13, weight: .bold))
                        .foregroundStyle(palette.inkPrimary)
                    SecureField("Paste \(model.selectedAgent.displayName) API Key...", text: $model.apiKeyInput)
                        .textFieldStyle(.roundedBorder)
                    Button("Save to Keychain") {
                        model.connectApiKey()
                    }
                    .tint(palette.brandCrimson)
                    .didynamicIslandButton(prominent: true)
                }
                .padding(12)
                .didynamicCardSurface(palette: palette)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        ForEach(model.chatByProvider[model.selectedAgent] ?? []) { msg in
                            Text(msg.text)
                                .font(.system(size: 12))
                                .foregroundStyle(msg.role == "user" ? palette.ctaInk : palette.inkPrimary)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(
                                    msg.role == "user" ? palette.brandCrimson : palette.cardFill,
                                    in: RoundedRectangle(cornerRadius: IslandPalette.controlRadius, style: .continuous)
                                )
                        }
                    }
                    .padding(8)
                }
                .didynamicCardSurface(palette: palette)

                HStack(spacing: 6) {
                    TextField("Ask \(model.selectedAgent.displayName)...", text: $model.chatDraft)
                        .textFieldStyle(.plain)
                        .foregroundStyle(palette.inkPrimary)
                        .onSubmit { model.sendChatPrompt() }
                    Button("Send") {
                        model.sendChatPrompt()
                    }
                    .tint(palette.brandCrimson)
                    .didynamicIslandButton(prominent: true)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .didynamicCardSurface(palette: palette, cornerRadius: IslandPalette.controlRadius)
            }
        }
    }

    private func settingsTab(palette: IslandPalette) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 6) {
                Text("SCREEN POSITION (4 EDGES)")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(palette.inkMuted)
                HStack(spacing: 6) {
                    ForEach(IslandScreenEdge.allCases, id: \.rawValue) { edge in
                        let active = model.screenEdge == edge
                        Button {
                            model.screenEdge = edge
                            onEdgeChanged(edge)
                        } label: {
                            Text(edge.label)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(active ? palette.ctaInk : palette.inkSecondary)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 5)
                                .background(
                                    active ? palette.brandCrimson : palette.cardFill,
                                    in: RoundedRectangle(cornerRadius: IslandPalette.controlRadius, style: .continuous)
                                )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(10)
            .didynamicCardSurface(palette: palette)
        }
    }

    private func bottomDock(palette: IslandPalette) -> some View {
        HStack {
            Spacer()
            Group {
                HStack(spacing: 6) {
                    ForEach(IslandDockTab.allCases) { tab in
                        let selected = model.activeTab == tab
                        Button {
                            model.activeTab = tab
                        } label: {
                            Image(systemName: tab.symbolName)
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(selected ? palette.accent : palette.inkSecondary)
                                .frame(width: 32, height: 28)
                                .background {
                                    if selected {
                                        Color.clear
                                            .didynamicActiveCapsule(
                                                palette: palette,
                                                morphID: "active-dock-pill",
                                                in: indicatorNamespace
                                            )
                                    }
                                }
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(tab.title)
                    }
                }
                .padding(3)
                .didynamicCardSurface(palette: palette, cornerRadius: 999)
            }
            Spacer()
            Button {
                model.expanded = false
            } label: {
                Image(systemName: "chevron.up")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(palette.inkMuted)
                    .frame(width: 28, height: 28)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Collapse Didynamic Island")
        }
    }
}
