/// Speed Test: runs macOS's `networkQuality` and charts the results over time.
import SwiftUI
import BandwiseCore

struct SpeedTestPage: View {
    @ObservedObject var model: Model

    var body: some View {
        let tests = model.speedTests()
        let latest = tests.first
        Page("Speed Test", subtitle: "How fast your broadband is, measured by macOS") {
            Button {
                model.runSpeedTest()
            } label: {
                if model.speedTestRunning {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Testing… about 20 seconds")
                    }
                } else {
                    Label("Run Speed Test", systemImage: "play.fill")
                }
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            .disabled(model.speedTestRunning)
        } content: {
            HStack(spacing: 16) {
                StatTile(title: "Download", symbol: "arrow.down", value: latest.map { formatBits($0.downBps) } ?? "–",
                         caption: average(tests, \.downBps).map { "30-day average \(formatBits($0))" } ?? "No tests yet")
                StatTile(title: "Upload", symbol: "arrow.up", value: latest.map { formatBits($0.upBps) } ?? "–",
                         caption: average(tests, \.upBps).map { "30-day average \(formatBits($0))" } ?? "No tests yet")
                StatTile(title: "Latency", symbol: "timer",
                         value: latest.map { "\(Int($0.latencyMs.rounded())) ms" } ?? "–",
                         caption: "Idle round trip; lower is better")
                StatTile(title: "Responsiveness", symbol: "waveform.path.ecg",
                         value: latest.map { "\(Int($0.rpm.rounded())) RPM" } ?? "–",
                         caption: "Round trips per minute under load; higher is better")
            }
            Card("History", subtitle: "Each test uses about 80 MB of data") {
                if tests.count < 2 {
                    Text(tests.isEmpty ? "Run a test to start the history." : "Run another test to see a trend.")
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 120)
                } else {
                    SeriesLegend()
                    SpeedHistoryChart(tests: tests)
                }
            }
            if !tests.isEmpty {
                Card("Results") {
                    VStack(spacing: 0) {
                        HStack {
                            Text("Date").frame(maxWidth: .infinity, alignment: .leading)
                            Text("Download").frame(width: 110, alignment: .trailing)
                            Text("Upload").frame(width: 110, alignment: .trailing)
                            Text("Latency").frame(width: 90, alignment: .trailing)
                        }
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .padding(.bottom, 8)
                        ForEach(tests.prefix(20)) { test in
                            Divider().opacity(0.5)
                            HStack {
                                Text(test.date.formatted(date: .abbreviated, time: .shortened))
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                Text(formatBits(test.downBps)).frame(width: 110, alignment: .trailing)
                                Text(formatBits(test.upBps)).frame(width: 110, alignment: .trailing)
                                Text("\(Int(test.latencyMs.rounded())) ms").frame(width: 90, alignment: .trailing)
                            }
                            .monospacedDigit()
                            .padding(.vertical, 6)
                        }
                    }
                }
            }
        }
    }

    private func average(_ tests: [SpeedTest], _ value: KeyPath<SpeedTest, Double>) -> Double? {
        let recent = tests.filter { $0.date > Date().addingTimeInterval(-30 * 86_400) }
        guard !recent.isEmpty else { return nil }
        return recent.map { $0[keyPath: value] }.reduce(0, +) / Double(recent.count)
    }
}
