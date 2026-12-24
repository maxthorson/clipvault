import AppKit
import SwiftUI

/// Progress through a whole scan, not one clip, so the button fills only once.
struct ScanProgress: Equatable {
    private(set) var total = 0
    private(set) var finished: Set<Int> = []
    private(set) var fraction = 0.0

    var clip: Int { min(total, finished.count + 1) }

    mutating func begin(total: Int) { self = ScanProgress(total: max(0, total)) }

    /// Reading the video takes most of a clip's time, so it gets most of the bar.
    mutating func update(job: Int, stage: String, segment: Double? = nil) {
        guard total > 0 else { return }
        let share: Double
        switch stage {
        case "visionSegment": share = 0.08 + 0.72 * min(1, max(0, segment ?? 0))
        case "probing": share = 0
        case "extracting_frames", "analyzing_vision": share = 0.05
        case "extracting_audio", "transcribing": share = 0.82
        case "hud": share = 0.88
        case "synthesizing", "embedding": share = 0.96
        case "complete", "failed_retryable", "failed_terminal", "unavailable", "cancelled":
            finished.insert(job)
            share = 0
        default: return
        }
        // Cached stages can report out of order. The bar never moves backwards.
        fraction = min(1, max(fraction, (Double(finished.count) + share) / Double(total)))
    }

    private init(total: Int) { self.total = total }
    init() {}
}

/// The sidebar's Scan control. At rest it is a solid button. Pressing it drains
/// the color, which then fills back up as the scan runs, so full means ready.
struct ScanButton: View {
    enum Phase: Equatable {
        case ready
        case scanning(Double)
        case stopping(Double)
        case done

        var fill: Double {
            switch self {
            case .ready, .done: 1
            // A sliver from the start, so the button never looks empty or stuck.
            case let .scanning(value), let .stopping(value): max(0.03, min(1, value))
            }
        }
        var isBusy: Bool { self != .ready && self != .done }
    }

    let phase: Phase
    var enabled = true
    var hasFolder = true
    /// Set only when drawing still frames. Otherwise the sheen moves by itself.
    var sheen: Double?
    var scanLibrary: () -> Void = {}
    var scanSelected: () -> Void = {}
    var stop: () -> Void = {}

    @State private var hovering = false
    @State private var pressed = false
    @Environment(\.vaultAccent) private var accent
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorSchemeContrast) private var contrast

    static let height: CGFloat = 40
    private static let sideWidth: CGFloat = 38
    private let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)

    private var title: String {
        switch phase {
        case .ready: hasFolder ? "Scan library" : "Choose clips…"
        case .scanning: "Scanning"
        case .stopping: "Stopping"
        case .done: "Done"
        }
    }
    private var symbol: String {
        switch phase {
        case .done: "checkmark"
        case .ready where !hasFolder: "film.stack"
        default: "arrow.triangle.2.circlepath"
        }
    }

    var body: some View {
        face
            .frame(height: Self.height)
            .scaleEffect(pressed && !reduceMotion ? 0.97 : 1)
            .brightness(pressed ? -0.08 : hovering && enabled && !phase.isBusy ? 0.05 : 0)
            .animation(VaultMotion.press, value: pressed)
            .animation(VaultMotion.press, value: hovering)
            .overlay { controls }
            .onHover { hovering = $0 }
    }

    /// The label is drawn twice, once for each background, and the fill reveals
    /// the dark one. Text stays readable on both sides of the moving edge.
    private var face: some View {
        ZStack {
            shape.fill(accent.opacity(0.2))
            label.foregroundStyle(available ? .primary : .secondary)
            ZStack {
                Rectangle().fill(accent)
                if phase.isBusy && !reduceMotion {
                    ScanSheen(position: sheen).accessibilityHidden(true)
                }
                label.foregroundStyle(.black.opacity(0.85))
            }
            .mask { ScanFill(fraction: fill) }
            .animation(reduceMotion ? nil : .spring(duration: 0.7, bounce: 0), value: fill)
        }
        .clipShape(shape)
        .overlay {
            shape.strokeBorder(contrast == .increased ? Color.primary.opacity(0.7) : .clear)
        }
        .accessibilityHidden(true)
    }

    private var label: some View {
        HStack(spacing: 8) {
            Image(systemName: symbol)
                .font(.body.weight(.semibold))
                .rotationEffect(.degrees(hovering && enabled && phase == .ready && !reduceMotion ? 180 : 0))
                .animation(.spring(duration: 0.5, bounce: 0), value: hovering)
                .contentTransition(.symbolEffect(.replace))
                .frame(width: 18)
            Text(title).font(.headline).contentTransition(.opacity)
            Spacer(minLength: 4)
            if case let .scanning(value) = phase {
                Text("\(Int((min(1, max(0, value)) * 100).rounded(.down)))%")
                    .font(.callout.monospacedDigit().weight(.semibold))
                    .contentTransition(.numericText(value: value))
            }
            Image(systemName: phase.isBusy ? "stop.fill" : "chevron.down")
                .font(phase.isBusy ? .callout : .caption.weight(.bold))
                .contentTransition(.symbolEffect(.replace))
                .opacity(phase == .done ? 0 : phase.isBusy && !stoppable ? 0.4 : 0.8)
                .frame(width: Self.sideWidth - 12)
        }
        .lineLimit(1)
        .padding(.leading, 12)
        .padding(.trailing, 6)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(reduceMotion ? nil : .spring(duration: 0.35, bounce: 0), value: phase)
    }

    /// Drained when it cannot be pressed, which keeps the label readable.
    private var available: Bool { enabled || phase.isBusy }
    private var fill: Double { available ? phase.fill : 0 }
    private var stoppable: Bool { if case .scanning = phase { true } else { false } }

    /// Invisible hit areas over the drawing, so the drawing never leaves the screen.
    private var controls: some View {
        HStack(spacing: 0) {
            if phase.isBusy {
                Color.clear
                    .accessibilityElement()
                    .accessibilityLabel(title)
                    .accessibilityValue("\(Int(phase.fill * 100)) percent")
                    .accessibilityAddTraits(.updatesFrequently)
                Button(action: stop) { hitArea }
                    .buttonStyle(ScanPress(pressed: .constant(false)))
                    .disabled(!stoppable)
                    .frame(width: Self.sideWidth)
                    .help("Stop after the current segment")
                    .accessibilityLabel("Stop after the current segment")
            } else {
                Button(action: hasFolder ? scanLibrary : scanSelected) { hitArea }
                    .buttonStyle(ScanPress(pressed: $pressed))
                    .keyboardShortcut("r", modifiers: .command)
                    .help(hasFolder ? "Find and index new clips (⌘R)" : "Choose clips to index")
                    .accessibilityLabel(hasFolder ? "Scan library" : "Choose clips")
                Menu {
                    Button("Scan library", systemImage: "rectangle.stack.badge.play", action: scanLibrary)
                        .disabled(!hasFolder)
                    Button("Selected clips…", systemImage: "film.stack", action: scanSelected)
                } label: { hitArea }
                    .menuStyle(.button)
                    .menuIndicator(.hidden)
                    .buttonStyle(.plain)
                    .frame(width: Self.sideWidth)
                    .help("More ways to scan")
                    .accessibilityLabel("More ways to scan")
            }
        }
        .disabled(!enabled && !phase.isBusy)
    }

    private var hitArea: some View {
        Color.clear.frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
    }
}

/// The filled part of the button. Its leading edge is rounded until it arrives.
private struct ScanFill: Shape {
    var fraction: Double
    var animatableData: Double {
        get { fraction }
        set { fraction = newValue }
    }

    func path(in rect: CGRect) -> Path {
        var filled = rect
        filled.size.width *= min(1, max(0, fraction))
        return Path(roundedRect: filled, cornerRadii: .init(bottomTrailing: 8, topTrailing: 8), style: .continuous)
    }
}

/// A soft band of light crossing the fill. Core Animation runs it, so a long
/// scan does not redraw the sidebar for every frame.
private struct ScanSheen: View {
    var position: Double?
    static let colors: [Color] = [.white.opacity(0), .white.opacity(0.38), .white.opacity(0)]

    var body: some View {
        if let position {
            GeometryReader { proxy in
                LinearGradient(colors: Self.colors, startPoint: .leading, endPoint: .trailing)
                    .frame(width: Band.width)
                    .offset(x: -Band.width + position * (proxy.size.width + Band.width))
            }
        } else {
            Moving()
        }
    }

    private struct Moving: NSViewRepresentable {
        func makeNSView(context: Context) -> Band { Band() }
        func updateNSView(_ view: Band, context: Context) {}
    }

    final class Band: NSView {
        static let width: CGFloat = 70
        private let light = CAGradientLayer()

        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            light.colors = ScanSheen.colors.map { NSColor($0).cgColor }
            light.startPoint = CGPoint(x: 0, y: 0.5)
            light.endPoint = CGPoint(x: 1, y: 0.5)
            layer?.addSublayer(light)
        }
        @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func layout() {
            super.layout()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            light.frame = CGRect(x: -Self.width, y: 0, width: Self.width, height: bounds.height)
            CATransaction.commit()
            let pass = CABasicAnimation(keyPath: "position.x")
            pass.fromValue = -Self.width / 2
            pass.toValue = bounds.width + Self.width / 2
            pass.duration = 1.5
            pass.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            let cycle = CAAnimationGroup()
            cycle.animations = [pass]
            cycle.duration = 2.4
            cycle.repeatCount = .infinity
            light.add(cycle, forKey: "sheen")
        }
    }
}

private struct ScanPress: ButtonStyle {
    @Binding var pressed: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.onChange(of: configuration.isPressed) { _, isPressed in pressed = isPressed }
    }
}

/// The foot of the sidebar: the button, and one line about what is going on.
struct ScanControl: View {
    let model: AppModel
    @State private var justFinished = false

    private var phase: ScanButton.Phase {
        guard model.isIndexing else { return justFinished ? .done : .ready }
        return model.status == "Stopping safely…" ? .stopping(model.scan.fraction) : .scanning(model.scan.fraction)
    }
    private var activity: String {
        let detail = model.indexingDetail.isEmpty ? "Updating the local index…" : model.indexingDetail
        return model.scan.total > 1 ? "Clip \(model.scan.clip) of \(model.scan.total) · \(detail)" : detail
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !model.isIndexing && !model.batchNotice.isEmpty {
                HStack(alignment: .firstTextBaseline) {
                    Text(model.batchNotice).lineLimit(6).help(model.batchNotice)
                    if model.batchNeedsAttention {
                        Spacer(minLength: 6)
                        Button("Show") { model.selectedDestination = .jobs }
                            .buttonStyle(.plain)
                            .fontWeight(.semibold)
                            .help("Show the clips that need attention in Activity")
                    }
                }
                .font(.caption)
            }
            ScanButton(phase: phase, enabled: !model.isGameRunning, hasFolder: !model.clipsFolder.isEmpty,
                       scanLibrary: model.scanAndIndex, scanSelected: model.chooseAndIndexClips, stop: model.cancelIndexing)
            Group {
                if model.isIndexing {
                    Text(activity).lineLimit(1).truncationMode(.tail).help(activity)
                        .accessibilityLabel("Indexing status: \(activity)")
                } else {
                    HStack {
                        if model.isGameRunning { Text("Paused while a game runs") } else { LastScan(at: model.lastScanAt) }
                        Spacer()
                        Text("\(model.indexedClipCount) \(model.indexedClipCount == 1 ? "clip" : "clips")").monospacedDigit()
                    }
                }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        }
        .padding(14)
        .overlay(alignment: .top) { Divider() }
        .onChange(of: model.isIndexing) { _, isIndexing in
            justFinished = !isIndexing && ["", "Library is up to date"].contains(model.batchNotice)
        }
        .task(id: justFinished) {
            guard justFinished else { return }
            try? await Task.sleep(for: .seconds(2.5))
            if !Task.isCancelled { justFinished = false }
        }
    }
}

/// Counts up by itself. Nothing else redraws this corner while the app is idle.
private struct LastScan: View {
    let at: String

    var body: some View {
        TimelineView(.periodic(from: .now, by: 30)) { _ in Text(AppModel.scanLabel(at)) }
    }
}
