/// Results of macOS's built-in `networkQuality` speed test.
import Foundation

public struct SpeedTest: Equatable, Identifiable {
    public let date: Date
    public let downBps: Double
    public let upBps: Double
    public let latencyMs: Double
    public let rpm: Double
    public var id: Date { date }

    public init(date: Date, downBps: Double, upBps: Double, latencyMs: Double, rpm: Double) {
        self.date = date
        self.downBps = downBps
        self.upBps = upBps
        self.latencyMs = latencyMs
        self.rpm = rpm
    }
}

/// Reads `networkQuality -c` JSON; nil when the run produced no throughput figures.
public func parseSpeedTest(_ json: Data, date: Date) -> SpeedTest? {
    guard let object = try? JSONSerialization.jsonObject(with: json) as? [String: Any],
          let down = object["dl_throughput"] as? Double,
          let up = object["ul_throughput"] as? Double
    else { return nil }
    return SpeedTest(date: date, downBps: down, upBps: up,
                     latencyMs: object["base_rtt"] as? Double ?? 0,
                     rpm: object["responsiveness"] as? Double ?? 0)
}
