import AppKit
import Foundation

final class GameActivityMonitor {
    private var bundleIDs: Set<String> = []
    private var observers: [NSObjectProtocol] = []
    var onActivityChanged: ((Bool) -> Void)?

    init() {
        let center = NSWorkspace.shared.notificationCenter
        observers = [
            center.addObserver(forName: NSWorkspace.didLaunchApplicationNotification, object: nil, queue: .main) { [weak self] _ in self?.publish() },
            center.addObserver(forName: NSWorkspace.didTerminateApplicationNotification, object: nil, queue: .main) { [weak self] _ in self?.publish() },
        ]
    }

    deinit { observers.forEach(NSWorkspace.shared.notificationCenter.removeObserver) }

    func configure(bundleIDs: [String]) {
        self.bundleIDs = Set(bundleIDs)
        publish()
    }

    private func publish() {
        let running = NSWorkspace.shared.runningApplications.contains { application in
            guard let identifier = application.bundleIdentifier else { return false }
            return bundleIDs.contains(identifier)
        }
        onActivityChanged?(running)
    }
}
