import Foundation

/// Turns a burst of requests into a few. The first runs at once. Later ones wait
/// until `interval` has passed and the previous run has finished, and any number of
/// them become one last run, so the final state is always fetched.
@MainActor
final class Coalescer {
    typealias Work = (_ done: @escaping () -> Void) -> Void

    private let interval: Duration
    private let work: Work
    private var wanted = false
    private var running = false
    private var timer: Task<Void, Never>?
    private var lastStart: ContinuousClock.Instant?

    init(every interval: Duration, work: @escaping Work) {
        self.interval = interval
        self.work = work
    }

    func request() {
        wanted = true
        runIfReady()
    }

    private func runIfReady() {
        guard wanted, !running, timer == nil else { return }
        if let lastStart {
            let wait = interval - (ContinuousClock.now - lastStart)
            if wait > .zero {
                timer = Task { [weak self] in
                    try? await Task.sleep(for: wait)
                    self?.timer = nil
                    self?.runIfReady()
                }
                return
            }
        }
        wanted = false
        running = true
        lastStart = .now
        work { [weak self] in
            self?.running = false
            self?.runIfReady()
        }
    }
}
