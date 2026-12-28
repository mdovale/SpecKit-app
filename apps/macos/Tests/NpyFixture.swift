import CryptoKit
import Foundation

enum NpyFixture {
    static func write(samples: [Double], to url: URL) throws {
        var payload = Data()
        payload.append(contentsOf: [0x93, 0x4E, 0x55, 0x4D, 0x50, 0x59, 0x01, 0x00])
        var header = "{'descr': '<f8', 'fortran_order': False, 'shape': (\(samples.count),), }"
        while (10 + header.utf8.count + 1) % 64 != 0 {
            header.append(" ")
        }
        header.append("\n")
        var headerLen = UInt16(header.utf8.count).littleEndian
        withUnsafeBytes(of: &headerLen) { payload.append(contentsOf: $0) }
        payload.append(contentsOf: header.utf8)
        for sample in samples {
            var bits = sample.bitPattern.littleEndian
            withUnsafeBytes(of: &bits) { payload.append(contentsOf: $0) }
        }
        try payload.write(to: url)
    }

    static func scratchDirectory() throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("speckit-macos-tests", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    static func smallRecord(count: Int = 512) throws -> URL {
        let url = try scratchDirectory().appendingPathComponent("small-\(count).npy")
        var samples = [Double](repeating: 0, count: count)
        var seed: UInt64 = 1
        for i in 0..<count {
            seed = seed &* 6364136223846793005 &+ 1
            samples[i] = Double(Int64(bitPattern: seed) % 10_000) / 10_000.0
        }
        try write(samples: samples, to: url)
        return url
    }

    static func sha256(of url: URL) throws -> String {
        let data = try Data(contentsOf: url)
        return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
}
