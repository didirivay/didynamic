import Foundation

public struct NowPlayingSnapshot: Sendable, Equatable {
    public var available: Bool
    public var playing: Bool
    public var videoId: String
    public var title: String
    public var artist: String
    public var positionMs: Int
    public var durationMs: Int

    public static let idle = NowPlayingSnapshot(
        available: false,
        playing: false,
        videoId: "",
        title: "Didynamic",
        artist: "Ready to play",
        positionMs: 0,
        durationMs: 0
    )
}

public struct TrackSummary: Identifiable, Sendable, Equatable {
    public let id: String
    public let title: String
    public let artist: String
}

public struct SyncedLyricLine: Identifiable, Sendable, Equatable {
    public let id: Int
    public let timeMs: Int
    public let text: String
}

public enum DesktopSettingsSync {
    public static func defaultSettingsURL() -> URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".config", isDirectory: true)
            .appendingPathComponent("metrolist", isDirectory: true)
            .appendingPathComponent("settings.properties", isDirectory: false)
    }

    public static func readProperties(at url: URL) -> [String: String] {
        guard let raw = try? String(contentsOf: url, encoding: .utf8) else {
            return [:]
        }
        var result: [String: String] = [:]
        for line in raw.components(separatedBy: .newlines) {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty || trimmed.hasPrefix("#") || trimmed.hasPrefix("!") {
                continue
            }
            if let eqIdx = trimmed.firstIndex(of: "=") {
                let key = String(trimmed[..<eqIdx]).trimmingCharacters(in: .whitespaces)
                let val = String(trimmed[trimmed.index(after: eqIdx)...]).trimmingCharacters(in: .whitespaces)
                result[key] = val
            }
        }
        return result
    }

    public static func readRemotePort(at url: URL) -> Int {
        let props = readProperties(at: url)
        if let rawPort = props["remoteApiPort"], let port = Int(rawPort), (1024...65535).contains(port) {
            return port
        }
        return 8765
    }
}

public actor MetrolistLocalClient {
    private let session: URLSession
    private let settingsURL: URL
    private var bearerToken: String

    public init(settingsURL: URL = DesktopSettingsSync.defaultSettingsURL(), bearerToken: String = "") {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 3.0
        self.session = URLSession(configuration: config)
        self.settingsURL = settingsURL
        self.bearerToken = bearerToken
    }

    private func baseURL() -> URL {
        let port = DesktopSettingsSync.readRemotePort(at: settingsURL)
        return URL(string: "http://127.0.0.1:\(port)")!
    }

    private func authorizedRequest(path: String, method: String = "GET", body: Data? = nil) -> URLRequest {
        var req = URLRequest(url: baseURL().appendingPathComponent(path))
        req.httpMethod = method
        if !bearerToken.isEmpty {
            req.setValue("Bearer \(bearerToken)", forHTTPHeaderField: "Authorization")
        }
        if let body {
            req.httpBody = body
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        return req
    }

    public func fetchNowPlaying() async -> NowPlayingSnapshot {
        let req = authorizedRequest(path: "api/v1/now-playing")
        guard let (data, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse,
              (200..<300).contains(http.statusCode),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return .idle
        }
        let playing = (obj["isPlaying"] as? Bool) ?? (obj["playing"] as? Bool) ?? false
        let pos = (obj["positionMs"] as? Int) ?? 0
        let dur = (obj["durationMs"] as? Int) ?? 0
        if let song = obj["song"] as? [String: Any] {
            let vid = (song["id"] as? String) ?? (song["videoId"] as? String) ?? ""
            let title = (song["title"] as? String) ?? "Didynamic"
            let artist = (song["artists"] as? String) ?? (song["artist"] as? String) ?? ""
            return NowPlayingSnapshot(
                available: !title.isEmpty,
                playing: playing,
                videoId: vid,
                title: title,
                artist: artist,
                positionMs: pos,
                durationMs: dur
            )
        }
        return .idle
    }

    public func sendPlaybackCommand(_ action: String) async {
        let req = authorizedRequest(path: "api/v1/player/\(action)", method: "POST")
        _ = try? await session.data(for: req)
    }

    public func searchSongs(query: String) async -> [TrackSummary] {
        guard !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return [] }
        var comps = URLComponents(url: baseURL().appendingPathComponent("api/v1/search"), resolvingAgainstBaseURL: false)
        comps?.queryItems = [URLQueryItem(name: "q", value: query)]
        guard let url = comps?.url else { return [] }
        var req = URLRequest(url: url)
        if !bearerToken.isEmpty {
            req.setValue("Bearer \(bearerToken)", forHTTPHeaderField: "Authorization")
        }
        guard let (data, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse,
              (200..<300).contains(http.statusCode),
              let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let items = root["songs"] as? [[String: Any]] else {
            return []
        }
        return items.compactMap { item in
            guard let id = (item["id"] as? String) ?? (item["videoId"] as? String),
                  let title = item["title"] as? String else { return nil }
            let artist = (item["artists"] as? String) ?? (item["artist"] as? String) ?? ""
            return TrackSummary(id: id, title: title, artist: artist)
        }
    }

    public func playSong(videoId: String) async {
        let payload = try? JSONSerialization.data(withJSONObject: ["videoIds": [videoId], "shuffle": false])
        let req = authorizedRequest(path: "api/v1/player/play", method: "POST", body: payload)
        _ = try? await session.data(for: req)
    }

    public func fetchSyncedLyrics(title: String, artist: String) async -> [SyncedLyricLine] {
        guard !title.isEmpty else { return [] }
        var comps = URLComponents(string: "https://lrclib.net/api/get")
        comps?.queryItems = [
            URLQueryItem(name: "track_name", value: title),
            URLQueryItem(name: "artist_name", value: artist)
        ]
        guard let url = comps?.url,
              let (data, resp) = try? await session.data(from: url),
              let http = resp as? HTTPURLResponse,
              (200..<300).contains(http.statusCode),
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let synced = json["syncedLyrics"] as? String else {
            return []
        }
        return Self.parseLrc(synced)
    }

    public static func parseLrc(_ lrc: String) -> [SyncedLyricLine] {
        var parsed: [SyncedLyricLine] = []
        var lineIndex = 0
        for rawLine in lrc.components(separatedBy: .newlines) {
            guard rawLine.hasPrefix("["), let closeBracket = rawLine.firstIndex(of: "]") else { continue }
            let stamp = String(rawLine[rawLine.index(after: rawLine.startIndex)..<closeBracket])
            let lyric = String(rawLine[rawLine.index(after: closeBracket)...]).trimmingCharacters(in: .whitespaces)
            let parts = stamp.split(separator: ":")
            guard parts.count == 2, let mins = Int(parts[0]), let secs = Double(parts[1]) else { continue }
            let totalMs = mins * 60_000 + Int(secs * 1000.0)
            parsed.append(SyncedLyricLine(id: lineIndex, timeMs: totalMs, text: lyric))
            lineIndex += 1
        }
        return parsed
    }
}
