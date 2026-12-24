import AppKit
import AVFoundation
import AVKit
import SwiftUI

/// Owns playback for one open clip. Every control goes through here, so the
/// button, the timeline, the keyboard and full screen can never disagree.
///
/// Three rules keep it steady. `isPlaying` is what the person asked for, and it
/// changes the moment they ask. Only one seek runs at a time, and the newest
/// request replaces any that is waiting. While a seek is pending, the shown time
/// is the requested one, so the playhead never jumps back.
@MainActor @Observable
final class Playback {
    private(set) var time = 0.0
    private(set) var duration = 0.0
    private(set) var isPlaying = false
    private(set) var isReady = false
    private(set) var isScrubbing = false
    private(set) var failure = ""
    var volume: Float = 1 { didSet { player.volume = volume } }

    /// Made on first use. SwiftUI creates and drops a `Playback` each time it redraws the
    /// parent of the clip page, and a player is far too expensive for that.
    @ObservationIgnored private(set) lazy var player: AVPlayer = {
        let player = AVPlayer()
        player.actionAtItemEnd = .pause
        return player
    }()
    @ObservationIgnored private var target: Double?
    @ObservationIgnored private var seeking = false
    /// Work for an earlier clip checks this and stops.
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var ticker: Any?
    @ObservationIgnored private var watches: [NSKeyValueObservation] = []
    @ObservationIgnored private var ending: NSObjectProtocol?

    var isAtEnd: Bool { duration > 0 && time >= duration - 0.05 }

    /// The position to draw right now. Smoother than `time`, which ticks.
    var now: Double {
        guard isReady, !isScrubbing, !seeking, target == nil else { return time }
        return clamp(player.currentTime().seconds)
    }

    // MARK: Loading

    /// `length` is a first estimate, so the timeline works before the file opens.
    func prepare(length: Double, start: Double = 0, playing: Bool = false) {
        unload()
        duration = max(0, length)
        time = clamp(start)
        target = time > 0 ? time : nil
        isPlaying = playing
    }

    func load(_ item: AVPlayerItem) {
        let current = generation
        watches = [
            item.observe(\.status, options: [.initial, .new]) { [weak self] _, _ in
                Task { @MainActor in self?.statusChanged(item, current) }
            },
            player.observe(\.timeControlStatus) { [weak self] _, _ in
                Task { @MainActor in self?.checkForOutsidePause(current) }
            },
        ]
        ending = NotificationCenter.default.addObserver(
            forName: AVPlayerItem.didPlayToEndTimeNotification, object: item, queue: .main
        ) { [weak self] _ in MainActor.assumeIsolated { self?.reachedEnd(current) } }
        ticker = player.addPeriodicTimeObserver(
            forInterval: CMTime(value: 1, timescale: 10), queue: .main
        ) { [weak self] _ in MainActor.assumeIsolated { self?.tick(current) } }
        player.replaceCurrentItem(with: item)
    }

    func unload() {
        generation += 1
        if let ticker { player.removeTimeObserver(ticker) }
        if let ending { NotificationCenter.default.removeObserver(ending) }
        watches.forEach { $0.invalidate() }
        (ticker, ending, watches) = (nil, nil, [])
        player.pause()
        player.replaceCurrentItem(with: nil)
        (time, duration, target, seeking) = (0, 0, nil, false)
        (isPlaying, isReady, isScrubbing, failure) = (false, false, false, "")
    }

    // MARK: Controls

    func toggle() { isPlaying ? pause() : play() }

    /// Works at any moment. Before the clip has opened it starts once it can, and
    /// after the end it starts again from the beginning.
    func play() {
        guard failure.isEmpty else { return }
        if isAtEnd { seek(to: 0) }
        isPlaying = true
        resume()
    }

    func pause() {
        isPlaying = false
        player.pause()
    }

    func seek(to seconds: Double, thenPlay: Bool = false) {
        time = clamp(seconds)
        target = time
        chase()
        if thenPlay { play() }
    }

    func skip(_ seconds: Double) { seek(to: now + seconds) }

    /// Follows the pointer. Playback holds still and carries on afterwards.
    func scrub(to seconds: Double) {
        if !isScrubbing {
            isScrubbing = true
            player.pause()
        }
        time = clamp(seconds)
        target = time
        chase()
    }

    func endScrub() {
        guard isScrubbing else { return }
        isScrubbing = false
        target = time
        chase()
        if isAtEnd { isPlaying = false }
        resume()
    }

    /// The start to jump to. Going back returns to the current moment first, and
    /// to the one before it if this one has only just begun.
    /// Moments under a second away are skipped, or a press would seem to do nothing.
    static func neighbor(of time: Double, in starts: [Double], forward: Bool) -> Double? {
        forward ? starts.sorted().first { $0 > time + 1 } : starts.sorted().last { $0 < time - 1 }
    }

    // MARK: Player events

    private func clamp(_ seconds: Double) -> Double {
        guard seconds.isFinite else { return time }
        return duration > 0 ? min(max(0, seconds), duration) : max(0, seconds)
    }

    private func chase() {
        guard isReady, !seeking, let wanted = target else { return }
        target = nil
        seeking = true
        let current = generation
        // A rough frame keeps up with a moving pointer. The last one is exact.
        let slack = isScrubbing ? CMTime(value: 1, timescale: 10) : .zero
        player.seek(to: CMTime(seconds: wanted, preferredTimescale: 600), toleranceBefore: slack, toleranceAfter: slack) {
            [weak self] _ in
            Task { @MainActor in
                guard let self, self.generation == current else { return }
                self.seeking = false
                self.chase()
                self.resume()
            }
        }
    }

    /// Starts the player once nothing is in the way. Playing during a seek away
    /// from the end would stop again at once, so it waits for the seek.
    private func resume() {
        guard isPlaying, isReady, !isScrubbing, !seeking, target == nil, player.rate == 0 else { return }
        player.play()
    }

    private func statusChanged(_ item: AVPlayerItem, _ current: Int) {
        guard generation == current else { return }
        switch item.status {
        case .readyToPlay where !isReady:
            isReady = true
            let length = item.duration.seconds
            if length.isFinite && length > 0 { duration = length }
            if let wanted = target { target = min(wanted, duration) }
            chase()
            resume()
        case .failed:
            failure = item.error?.localizedDescription ?? "This clip can't be played"
            isPlaying = false
        default: break
        }
    }

    private func tick(_ current: Int) {
        guard generation == current, isReady, !isScrubbing, !seeking, target == nil else { return }
        let seconds = clamp(player.currentTime().seconds)
        if seconds != time { time = seconds }
    }

    private func reachedEnd(_ current: Int) {
        guard generation == current, !isScrubbing, !seeking, target == nil,
              player.currentTime().seconds >= duration - 0.25 else { return }
        isPlaying = false
        time = duration
    }

    /// Something else paused the player, such as unplugged headphones.
    private func checkForOutsidePause(_ current: Int) {
        guard generation == current, isPlaying, isReady, !isScrubbing, !seeking, target == nil,
              // The status lags behind a quick pause and play. The rate does not.
              player.rate == 0 else { return }
        isPlaying = false
    }
}

/// Shows the video and nothing else. The app's own controls sit below it.
struct PlayerSurface: NSViewRepresentable {
    let player: AVPlayer

    func makeNSView(context: Context) -> AVPlayerView {
        let view = QuietPlayerView()
        view.player = player
        view.controlsStyle = .none
        view.videoGravity = .resizeAspect
        view.allowsVideoFrameAnalysis = false
        return view
    }

    func updateNSView(_ view: AVPlayerView, context: Context) {
        if view.player !== player { view.player = player }
    }

    /// Never takes clicks or keyboard focus away from the controls.
    private final class QuietPlayerView: AVPlayerView {
        override var acceptsFirstResponder: Bool { false }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}

/// Full screen in its own window, on the same player, so nothing restarts.
/// The system controls appear here because the app's are out of sight.
@MainActor
final class FullScreenPlayer: NSObject, NSWindowDelegate {
    private(set) var window: NSWindow?

    func toggle(_ player: AVPlayer) {
        if let window { return window.toggleFullScreen(nil) }
        let screen = NSApp.keyWindow?.screen ?? .main
        let window = NSWindow(contentRect: (screen?.visibleFrame ?? .zero).insetBy(dx: 80, dy: 80),
                              styleMask: [.titled, .closable, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.backgroundColor = .black
        window.collectionBehavior = [.fullScreenPrimary, .fullScreenDisallowsTiling]
        window.title = "Clipvault player"
        let view = AVPlayerView()
        view.player = player
        view.controlsStyle = .floating
        view.showsFullScreenToggleButton = false
        view.allowsVideoFrameAnalysis = false
        window.contentView = view
        window.delegate = self
        self.window = window
        window.makeKeyAndOrderFront(nil)
        window.toggleFullScreen(nil)
    }

    func close() {
        window?.delegate = nil
        (window?.contentView as? AVPlayerView)?.player = nil
        window?.close()
        window = nil
    }

    func windowDidExitFullScreen(_ notification: Notification) { close() }
    func windowWillClose(_ notification: Notification) { close() }
}

/// Playback keys while a clip is open. A view shortcut only works when nothing
/// else has focus, so this looks at key presses before any view does.
struct PlayerKeys: NSViewRepresentable {
    enum Key: Equatable { case toggle, back, forward, previous, next, fullScreen }
    let fullScreen: FullScreenPlayer
    let press: (Key) -> Void

    static func key(code: UInt16, modifiers: NSEvent.ModifierFlags) -> Key? {
        let held = modifiers.intersection([.command, .option, .control, .shift])
        return switch (code, held) {
        case (49, []): .toggle
        case (123, []): .back
        case (124, []): .forward
        case (123, .command): .previous
        case (124, .command): .next
        case (3, []): .fullScreen
        default: nil
        }
    }

    func makeNSView(context: Context) -> Listener { Listener() }
    func updateNSView(_ view: Listener, context: Context) {
        view.press = press
        view.fullScreen = fullScreen
    }

    final class Listener: NSView {
        var press: ((Key) -> Void)?
        weak var fullScreen: FullScreenPlayer?
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard let window else { return }
            // A field on the page underneath may still have the cursor.
            window.makeFirstResponder(nil)
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                self?.handle(event) == true ? nil : event
            }
        }

        private func handle(_ event: NSEvent) -> Bool {
            guard let window, event.window === window || event.window === fullScreen?.window,
                  window.attachedSheet == nil,
                  let key = PlayerKeys.key(code: event.keyCode, modifiers: event.modifierFlags) else { return false }
            let focus = event.window?.firstResponder
            if focus is NSText { return false }
            // With full keyboard access on, Space belongs to the focused control.
            if key == .toggle && NSApp.isFullKeyboardAccessEnabled && focus !== event.window { return false }
            // Holding a key repeats seeking, not play and pause.
            if event.isARepeat && key != .back && key != .forward { return true }
            press?(key)
            return true
        }
    }
}
