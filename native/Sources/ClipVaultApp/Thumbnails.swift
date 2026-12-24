import AppKit
import ImageIO
import SwiftUI

/// Reads and decodes clip pictures away from the main thread and keeps recent ones.
final class ThumbnailStore: @unchecked Sendable {
    static let shared = ThumbnailStore()

    private final class Entry {
        let image: NSImage
        let modified: Date?

        init(image: NSImage, modified: Date?) {
            self.image = image
            self.modified = modified
        }
    }

    /// A card that scrolled away before its turn is skipped.
    private final class Ticket: @unchecked Sendable {
        private let lock = NSLock()
        private var dropped = false

        func drop() { lock.withLock { dropped = true } }
        var isDropped: Bool { lock.withLock { dropped } }
    }

    private let cache = NSCache<NSString, Entry>()
    private let queue = OperationQueue()

    private init() {
        cache.totalCostLimit = 128_000_000
        queue.maxConcurrentOperationCount = 4
        queue.qualityOfService = .userInitiated
    }

    /// The picture if it is already in memory. Never touches the disk.
    func cached(_ path: String) -> NSImage? { cache.object(forKey: path as NSString)?.image }

    /// The current picture, or nil when there is none or the task was cancelled.
    func load(_ path: String) async -> NSImage? {
        let ticket = Ticket()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { answer in
                queue.addOperation { answer.resume(returning: ticket.isDropped ? nil : self.read(path)) }
            }
        } onCancel: {
            ticket.drop()
        }
    }

    private func read(_ path: String) -> NSImage? {
        let modified = (try? FileManager.default.attributesOfItem(atPath: path))?[.modificationDate] as? Date
        let key = path as NSString
        if let entry = cache.object(forKey: key), entry.modified == modified { return entry.image }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: 1_280,
        ]
        guard let source = CGImageSourceCreateWithURL(DriveAccess.file(path) as CFURL, nil),
              let picture = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
            cache.removeObject(forKey: key)
            return nil
        }
        let image = NSImage(cgImage: picture, size: NSSize(width: picture.width, height: picture.height))
        cache.setObject(Entry(image: image, modified: modified), forKey: key, cost: picture.bytesPerRow * picture.height)
        return image
    }
}

struct ClipThumbnail: View {
    let path: String
    /// Changes when the picture may have been made again at the same path.
    var version = ""
    @State private var loaded: Loaded?

    private struct Loaded {
        let path: String
        let image: NSImage?
    }

    private var hasNoPicture: Bool { path.isEmpty || (loaded?.path == path && loaded?.image == nil) }
    private var image: NSImage? {
        guard !path.isEmpty else { return nil }
        return loaded?.path == path ? loaded?.image : ThumbnailStore.shared.cached(path)
    }

    var body: some View {
        // The frame sets the size and the image fills it. Letting the image
        // set the size makes cards wider than their column.
        Rectangle()
            .fill(Color.primary.opacity(0.055))
            .aspectRatio(16 / 9, contentMode: .fit)
            .overlay {
                if let image {
                    Image(nsImage: image).resizable().scaledToFill()
                } else if hasNoPicture {
                    Image(systemName: "play.rectangle")
                        .font(.largeTitle.weight(.light))
                        .foregroundStyle(.tertiary)
                }
            }
            .clipped()
            .task(id: [path, version]) {
                guard !path.isEmpty else { return }
                let image = await ThumbnailStore.shared.load(path)
                if !Task.isCancelled { loaded = Loaded(path: path, image: image) }
            }
            // The store decides what stays in memory, not every card ever scrolled past.
            .onDisappear { loaded = nil }
    }
}
