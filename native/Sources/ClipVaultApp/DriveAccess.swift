import Foundation

/// Clips often live on an external drive. A sleeping one can take ten seconds to
/// answer even "does this file exist", so the main thread never asks.
enum DriveAccess {
    private static let queue = DispatchQueue(label: "com.clipvault.drive", qos: .userInitiated, attributes: .concurrent)

    static func read<Value>(_ work: @escaping @Sendable () -> Value) async -> Value {
        await withCheckedContinuation { answer in
            queue.async { answer.resume(returning: work()) }
        }
    }

    static func exists(_ path: String) async -> Bool {
        await read { FileManager.default.fileExists(atPath: path) }
    }

    /// The plain `URL(fileURLWithPath:)` asks the drive whether the path is a folder.
    static func file(_ path: String) -> URL { URL(fileURLWithPath: path, isDirectory: false) }
}
