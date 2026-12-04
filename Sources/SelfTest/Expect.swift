/// Minimal assertion helper for the self-check runner.
import Foundation

nonisolated(unsafe) var failures = 0

/// Records a failure, with the calling file and line, when the condition is false.
func expect(_ condition: @autoclosure () -> Bool, file: String = #fileID, line: Int = #line) {
    if !condition() {
        failures += 1
        print("FAIL at \(file):\(line)")
    }
}
