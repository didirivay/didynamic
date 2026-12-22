import AppKit
import SwiftUI

@MainActor
final class FloatingIslandPanelController {
    private let panel: NSPanel
    private let viewModel = IslandViewModel()
    private var pollTimer: Timer?

    init() {
        let initialRect = NSRect(x: 0, y: 0, width: 288, height: 38)
        panel = NSPanel(
            contentRect: initialRect,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        panel.isFloatingPanel = true
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.hidesOnDeactivate = false

        let rootView = IslandContentView(model: viewModel) { [weak self] edge in
            self?.reposition(edge: edge)
        }
        panel.contentView = NSHostingView(rootView: rootView)
        reposition(edge: viewModel.screenEdge)
        panel.orderFrontRegardless()

        pollTimer = Timer.scheduledTimer(withTimeInterval: 1.5, repeats: true) { [weak self] _ in
            guard let self else { return }
            Task { @MainActor in
                await self.viewModel.pollNowPlaying()
                self.reposition(edge: self.viewModel.screenEdge)
            }
        }
    }

    func reposition(edge: IslandScreenEdge) {
        guard let screen = NSScreen.main else { return }
        let frame = screen.visibleFrame
        let targetSize = viewModel.expanded
            ? NSSize(width: 540, height: 360)
            : NSSize(width: 288, height: 38)
        let origin: NSPoint
        switch edge {
        case .top:
            origin = NSPoint(x: frame.midX - targetSize.width / 2, y: screen.frame.maxY - targetSize.height - 6)
        case .bottom:
            origin = NSPoint(x: frame.midX - targetSize.width / 2, y: frame.minY + 8)
        case .left:
            origin = NSPoint(x: frame.minX + 8, y: frame.midY - targetSize.height / 2)
        case .right:
            origin = NSPoint(x: frame.maxX - targetSize.width - 8, y: frame.midY - targetSize.height / 2)
        }
        panel.setFrame(NSRect(origin: origin, size: targetSize), display: true)
    }
}

@MainActor
final class DidynamicMacAppDelegate: NSObject, NSApplicationDelegate {
    private var controller: FloatingIslandPanelController?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
        controller = FloatingIslandPanelController()
    }
}

@main
struct DidynamicMacIslandApp {
    static func main() {
        let app = NSApplication.shared
        let delegate = DidynamicMacAppDelegate()
        app.delegate = delegate
        app.run()
    }
}
