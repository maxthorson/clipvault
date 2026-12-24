import Foundation

enum BackendClientError: LocalizedError {
    case notRunning
    case malformedResponse
    case backend(code: String, message: String)

    var errorDescription: String? {
        switch self {
        case .notRunning: return "Clipvault backend is not running."
        case .malformedResponse: return "Clipvault backend returned an invalid response."
        case let .backend(code, message): return "\(code): \(message)"
        }
    }
}

/// Splits the engine's output into lines. Replies can be many megabytes and arrive
/// in small pieces, so each byte is looked at only once.
struct LineBuffer {
    private var pending = Data()

    mutating func append(_ data: Data) -> [Data] {
        var lines: [Data] = []
        var start = data.startIndex
        while let newline = data[start...].firstIndex(of: 0x0A) {
            pending.append(data[start..<newline])
            if !pending.isEmpty { lines.append(pending) }
            pending = Data()
            start = data.index(after: newline)
        }
        pending.append(data[start...])
        return lines
    }
}

/// The end of a long text. Progress bars print for hours, and only the last part helps.
struct TextTail {
    let limit: Int
    private var bytes = Data()

    init(limit: Int) { self.limit = limit }

    mutating func append(_ data: Data) {
        bytes.append(data)
        // Cutting only at twice the limit keeps this cheap for many small pieces.
        if bytes.count > limit * 2 { bytes = Data(bytes.suffix(limit)) }
    }

    var text: String {
        String(decoding: bytes.suffix(limit), as: UTF8.self)
    }
}

/// Talks to the engine. Reading, parsing and building records happen on `queue`.
/// The main thread only receives finished values, in the order the engine sent them.
final class BackendClient {
    static let protocolVersion = 1

    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()
    private let errors = Pipe()
    private let queue = DispatchQueue(label: "com.clipvault.backend-protocol", qos: .userInitiated)
    /// Writing can wait for a busy engine. Replies must not wait with it.
    private let writer = DispatchQueue(label: "com.clipvault.backend-writer", qos: .userInitiated)
    private let diagnostics = DispatchQueue(label: "com.clipvault.backend-diagnostics", qos: .utility)
    private var buffer = LineBuffer()
    private var tail = TextTail(limit: 40_000)
    private var tailScheduled = false
    private var nextID = 1
    private var callbacks: [Int: (Result<Any, Error>) -> Void] = [:]

    /// The latest engine output, at most once a second.
    var onDiagnostic: ((String) -> Void)?
    var onTermination: ((Int32) -> Void)?
    var onEvent: ((String, [String: Any]) -> Void)?

    /// Starting a program can take seconds while macOS checks it, so this does not wait.
    func launch(executable: URL, arguments: [String], environment: [String: String],
                completion: @escaping (Error?) -> Void) {
        queue.async {
            do {
                try self.run(executable: executable, arguments: arguments, environment: environment)
                DispatchQueue.main.async { completion(nil) }
            } catch {
                DispatchQueue.main.async { completion(error) }
            }
        }
    }

    private func run(executable: URL, arguments: [String], environment: [String: String]) throws {
        process.executableURL = executable
        process.arguments = arguments
        process.environment = ProcessInfo.processInfo.environment.merging(environment) { _, new in new }
        process.standardInput = input
        process.standardOutput = output
        process.standardError = errors

        output.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            // No data means the engine is gone. The handler would be called forever.
            guard !data.isEmpty else { handle.readabilityHandler = nil; return }
            self?.queue.async { self?.consume(data) }
        }
        errors.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard !data.isEmpty else { handle.readabilityHandler = nil; return }
            self?.diagnostics.async { self?.keep(data) }
        }
        process.terminationHandler = { [weak self] process in
            let code = process.terminationStatus
            self?.queue.async {
                self?.failWaitingRequests()
                DispatchQueue.main.async { self?.onTermination?(code) }
            }
        }
        try process.run()
    }

    /// Everything kept of the engine's error output, up to this moment.
    var latestDiagnostic: String { diagnostics.sync { tail.text } }

    private func keep(_ data: Data) {
        tail.append(data)
        guard !tailScheduled else { return }
        tailScheduled = true
        diagnostics.asyncAfter(deadline: .now() + 1) { [weak self] in
            guard let self else { return }
            self.tailScheduled = false
            let text = self.tail.text
            DispatchQueue.main.async { self.onDiagnostic?(text) }
        }
    }

    func send(method: String, params: [String: Any] = [:], completion: @escaping (Result<Any, Error>) -> Void) {
        send(method: method, params: params, decode: { $0 }, completion: completion)
    }

    /// `decode` runs away from the main thread. Use it for anything longer than a few rows.
    func send<Value>(
        method: String, params: [String: Any] = [:], decode: @escaping (Any) -> Value?,
        completion: @escaping (Result<Value, Error>) -> Void
    ) {
        queue.async {
            guard self.process.isRunning else {
                DispatchQueue.main.async { completion(.failure(BackendClientError.notRunning)) }
                return
            }
            let id = self.nextID
            self.nextID += 1
            self.callbacks[id] = { result in
                let decoded: Result<Value, Error> = result.flatMap { value in
                    decode(value).map { .success($0) } ?? .failure(BackendClientError.malformedResponse)
                }
                DispatchQueue.main.async { completion(decoded) }
            }
            let request: [String: Any] = [
                "protocolVersion": Self.protocolVersion, "id": id,
                "method": method, "params": params,
            ]
            do {
                var data = try JSONSerialization.data(withJSONObject: request)
                data.append(0x0A)
                self.write(data, for: id)
            } catch {
                self.callbacks.removeValue(forKey: id)?(.failure(error))
            }
        }
    }

    private func write(_ data: Data, for id: Int) {
        writer.async {
            do {
                try self.input.fileHandleForWriting.write(contentsOf: data)
            } catch {
                self.queue.async { self.callbacks.removeValue(forKey: id)?(.failure(error)) }
            }
        }
    }

    func shutdown() {
        let writer = writer, input = input
        send(method: "shutdown") { _ in writer.async { input.fileHandleForWriting.closeFile() } }
    }

    /// The engine stopped, so these answers will never come.
    private func failWaitingRequests() {
        let waiting = callbacks.sorted { $0.key < $1.key }
        callbacks = [:]
        for (_, callback) in waiting { callback(.failure(BackendClientError.notRunning)) }
    }

    private func consume(_ data: Data) {
        for line in buffer.append(data) {
            guard let object = try? JSONSerialization.jsonObject(with: line) as? [String: Any] else { continue }
            route(object)
        }
    }

    private func route(_ object: [String: Any]) {
        if let event = object["event"] as? String {
            let payload = object["payload"] as? [String: Any] ?? [:]
            DispatchQueue.main.async { [weak self] in self?.onEvent?(event, payload) }
            return
        }
        guard let id = object["id"] as? Int, let callback = callbacks.removeValue(forKey: id) else { return }
        if let error = object["error"] as? [String: Any] {
            callback(.failure(BackendClientError.backend(
                code: error["code"] as? String ?? "BackendError",
                message: error["message"] as? String ?? "Unknown backend error"
            )))
        } else if let result = object["result"] {
            callback(.success(result))
        } else {
            callback(.failure(BackendClientError.malformedResponse))
        }
    }
}
