import AppKit
import SwiftUI
import Testing
@testable import ClipVaultApp

/// A page that fits only without its scroll bar once froze the window for good.
/// A Mac set to always show scroll bars (System Settings, Appearance) tests this fully.
/// With bars that show only while scrolling, the page can't freeze and this passes anyway.
@MainActor @Test func aPageOfPicturesSettlesAtEveryHeight() async throws {
    let width = 640.0
    var pictureWidths: Set<CGFloat> = []
    let page = SteadyScrollView {
        Color.black
            .aspectRatio(16 / 9, contentMode: .fit)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { pictureWidths.insert($0) }
    }
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 300),
                          styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: page)
    window.orderFrontRegardless()
    defer { window.close() }

    // A frozen main thread can't fail a test, so another thread ends the run.
    let watchdog = DispatchWorkItem { fatalError("The page never settled. The window is frozen.") }
    DispatchQueue.global().asyncAfter(deadline: .now() + 30, execute: watchdog)
    defer { watchdog.cancel() }

    // The picture is 360 points tall without a bar and about 351 beside one.
    for height in stride(from: 340.0, through: 370, by: 1) {
        window.setContentSize(NSSize(width: width, height: height))
        try await Task.sleep(for: .milliseconds(20))
    }
    #expect(pictureWidths.filter { $0 > 0 }.count == 1, "the bar changed the page's width: \(pictureWidths)")
}
