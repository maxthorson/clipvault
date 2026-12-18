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

final class BackendClient {
    static let protocolVersion = 1

    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()
    private let errors = Pipe()
    private let queue = DispatchQueue(label: "com.clipvault.backend-protocol")
    private var buffer = Data()
    private var nextID = 1
    private var callbacks: [Int: (Result<Any, Error>) -> Void] = [:]

    var onDiagnostic: ((String) -> Void)?
    var onTermination: ((Int32) -> Void)?
    var onEvent: ((String, [String: Any]) -> Void)?

    func launch(executable: URL, arguments: [String], environment: [String: String]) throws {
        process.executableURL = executable
        process.arguments = arguments
        process.environment = ProcessInfo.processInfo.environment.merging(environment) { _, new in new }
        process.standardInput = input
        process.standardOutput = output
        process.standardError = errors

        output.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard !data.isEmpty else { return }
            self?.queue.async { self?.consume(data) }
        }
        errors.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard let text = String(data: data, encoding: .utf8), !text.isEmpty else { return }
            DispatchQueue.main.async { self?.onDiagnostic?(text) }
        }
        process.terminationHandler = { [weak self] process in
            DispatchQueue.main.async { self?.onTermination?(process.terminationStatus) }
        }
        try process.run()
    }

    func send(method: String, params: [String: Any] = [:], completion: @escaping (Result<Any, Error>) -> Void) {
        queue.async {
            guard self.process.isRunning else {
                DispatchQueue.main.async { completion(.failure(BackendClientError.notRunning)) }
                return
            }
            let id = self.nextID
            self.nextID += 1
            self.callbacks[id] = { result in DispatchQueue.main.async { completion(result) } }
            let request: [String: Any] = [
                "protocolVersion": Self.protocolVersion, "id": id,
                "method": method, "params": params,
            ]
            do {
                var data = try JSONSerialization.data(withJSONObject: request)
                data.append(0x0A)
                try self.input.fileHandleForWriting.write(contentsOf: data)
            } catch {
                self.callbacks.removeValue(forKey: id)?(.failure(error))
            }
        }
    }

    func shutdown() {
        guard process.isRunning else { return }
        send(method: "shutdown") { [weak self] _ in self?.input.fileHandleForWriting.closeFile() }
    }

    private func consume(_ data: Data) {
        buffer.append(data)
        while let newline = buffer.firstIndex(of: 0x0A) {
            let line = buffer[..<newline]
            buffer.removeSubrange(...newline)
            guard !line.isEmpty,
                  let object = try? JSONSerialization.jsonObject(with: Data(line)) as? [String: Any]
            else { continue }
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
