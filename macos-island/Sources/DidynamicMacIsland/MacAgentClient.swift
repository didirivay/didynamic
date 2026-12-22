import Foundation
import Security

public enum MacAgentProvider: String, CaseIterable, Identifiable, Sendable {
    case antigravity
    case claude
    case codex
    case gpt
    case hermes

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .antigravity: return "Antigravity"
        case .claude: return "Claude"
        case .codex: return "Codex"
        case .gpt: return "GPT"
        case .hermes: return "Hermes"
        }
    }

    public var defaultEndpoint: String {
        switch self {
        case .antigravity: return "https://generativelanguage.googleapis.com/v1beta"
        case .claude: return "https://api.anthropic.com/v1/messages"
        case .codex: return "https://api.openai.com/v1/chat/completions"
        case .gpt: return "https://api.openai.com/v1/chat/completions"
        case .hermes: return "https://inference-api.nousresearch.com/v1/chat/completions"
        }
    }

    public var defaultModel: String {
        switch self {
        case .antigravity: return "gemini-2.5-flash"
        case .claude: return "claude-sonnet-4-5"
        case .codex: return "codex-mini-latest"
        case .gpt: return "gpt-4.1"
        case .hermes: return "Hermes-3-Llama-3.1-405B"
        }
    }
}

public struct AgentChatMessage: Identifiable, Sendable, Equatable {
    public let id: UUID
    public let role: String
    public let text: String

    public init(id: UUID = UUID(), role: String, text: String) {
        self.id = id
        self.role = role
        self.text = text
    }
}

public enum MacKeychainStore {
    private static let service = "com.didynamic.macos-island.apikeys"

    public static func saveKey(_ apiKey: String, for provider: MacAgentProvider) throws {
        let data = Data(apiKey.utf8)
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: provider.rawValue
        ]
        SecItemDelete(query as CFDictionary)
        var addQuery = query
        addQuery[kSecValueData as String] = data
        let status = SecItemAdd(addQuery as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw NSError(domain: "DidynamicKeychain", code: Int(status))
        }
    }

    public static func readKey(for provider: MacAgentProvider) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: provider.rawValue,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        guard status == errSecSuccess, let data = item as? Data else {
            return nil
        }
        return String(data: data, encoding: .utf8)
    }

    public static func deleteKey(for provider: MacAgentProvider) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: provider.rawValue
        ]
        SecItemDelete(query as CFDictionary)
    }
}

public actor MacAgentClient {
    private let session: URLSession

    public init() {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 45.0
        self.session = URLSession(configuration: config)
    }

    public nonisolated func discoverLocalAntigravitySessions() -> [String] {
        let brainURL = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".gemini", isDirectory: true)
            .appendingPathComponent("antigravity", isDirectory: true)
            .appendingPathComponent("brain", isDirectory: true)
        guard let entries = try? FileManager.default.contentsOfDirectory(atPath: brainURL.path) else {
            return []
        }
        return entries.filter { !$0.hasPrefix(".") }.sorted()
    }

    public func sendMessage(
        provider: MacAgentProvider,
        history: [AgentChatMessage],
        prompt: String
    ) async throws -> String {
        guard let apiKey = MacKeychainStore.readKey(for: provider), !apiKey.isEmpty else {
            throw NSError(
                domain: "DidynamicAgent",
                code: 401,
                userInfo: [NSLocalizedDescriptionKey: "Connect your \(provider.displayName) API Key in Keychain to chat."]
            )
        }

        func checkHTTP(_ response: URLResponse, providerName: String) throws {
            if let http = response as? HTTPURLResponse, !(200...299).contains(http.statusCode) {
                throw NSError(
                    domain: "DidynamicAgent",
                    code: http.statusCode,
                    userInfo: [NSLocalizedDescriptionKey: "\(providerName) returned HTTP \(http.statusCode)."]
                )
            }
        }

        switch provider {
        case .antigravity:
            let endpoint = "\(provider.defaultEndpoint)/models/\(provider.defaultModel):generateContent"
            guard let url = URL(string: endpoint) else {
                throw URLError(.badURL)
            }
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.setValue(apiKey, forHTTPHeaderField: "x-goog-api-key")
            let contents = (history + [AgentChatMessage(role: "user", text: prompt)]).map { msg in
                [
                    "role": msg.role == "assistant" ? "model" : "user",
                    "parts": [["text": msg.text]]
                ]
            }
            req.httpBody = try JSONSerialization.data(withJSONObject: ["contents": contents])
            let (data, resp) = try await session.data(for: req)
            try checkHTTP(resp, providerName: "Antigravity")
            if let root = try JSONSerialization.jsonObject(with: data) as? [String: Any],
               let candidates = root["candidates"] as? [[String: Any]],
               let content = candidates.first?["content"] as? [String: Any],
               let parts = content["parts"] as? [[String: Any]],
               let text = parts.first?["text"] as? String {
                return text
            }
            return "No response returned from Antigravity API."

        case .claude:
            guard let url = URL(string: provider.defaultEndpoint) else {
                throw URLError(.badURL)
            }
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.setValue(apiKey, forHTTPHeaderField: "x-api-key")
            req.setValue("2023-06-01", forHTTPHeaderField: "anthropic-version")
            let msgs = (history + [AgentChatMessage(role: "user", text: prompt)]).map {
                ["role": $0.role == "assistant" ? "assistant" : "user", "content": $0.text]
            }
            req.httpBody = try JSONSerialization.data(withJSONObject: [
                "model": provider.defaultModel,
                "max_tokens": 1024,
                "messages": msgs
            ])
            let (data, resp) = try await session.data(for: req)
            try checkHTTP(resp, providerName: "Claude")
            if let root = try JSONSerialization.jsonObject(with: data) as? [String: Any],
               let content = root["content"] as? [[String: Any]],
               let text = content.first?["text"] as? String {
                return text
            }
            return "No response returned from Claude."

        case .codex, .gpt, .hermes:
            guard let url = URL(string: provider.defaultEndpoint) else {
                throw URLError(.badURL)
            }
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")
            let msgs = (history + [AgentChatMessage(role: "user", text: prompt)]).map {
                ["role": $0.role == "assistant" ? "assistant" : "user", "content": $0.text]
            }
            req.httpBody = try JSONSerialization.data(withJSONObject: [
                "model": provider.defaultModel,
                "messages": msgs
            ])
            let (data, resp) = try await session.data(for: req)
            try checkHTTP(resp, providerName: provider.displayName)
            if let root = try JSONSerialization.jsonObject(with: data) as? [String: Any],
               let choices = root["choices"] as? [[String: Any]],
               let message = choices.first?["message"] as? [String: Any],
               let text = message["content"] as? String {
                return text
            }
            return "No response returned from \(provider.displayName)."
        }
    }
}
