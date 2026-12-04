/// Self-check for BandwiseCore: `swift run SelfTest` (offline), `swift run SelfTest live` (adds a network check).
/// Plain executable because Command Line Tools ship no test macro plugin.
import Foundation

var tests: [(String, () throws -> Void)] = [
    ("parsesNettopRowsAndSkipsHeader", parsesNettopRowsAndSkipsHeader),
    ("streamDropsLifetimeBlockAndHandlesSplitChunks", streamDropsLifetimeBlockAndHandlesSplitChunks),
    ("appNameFoldsHelpersIntoOutermostBundle", appNameFoldsHelpersIntoOutermostBundle),
    ("parsesKernelArpTableAndDropsBroadcastAndIncomplete", parsesKernelArpTableAndDropsBroadcastAndIncomplete),
    ("alertFiresOncePerPeriodAndOnlyWithALimit", alertFiresOncePerPeriodAndOnlyWithALimit),
    ("throttleScriptRejectsUnsafeInput", throttleScriptRejectsUnsafeInput),
    ("appleScriptEscapesQuotesAndBackslashes", appleScriptEscapesQuotesAndBackslashes),
    ("formatsBytes", formatsBytes),
    ("keysUseTheCalendarsLocalTime", keysUseTheCalendarsLocalTime),
    ("formatsRatesInBytesAndBits", formatsRatesInBytesAndBits),
    ("bundlePathIsTheOutermostApp", bundlePathIsTheOutermostApp),
    ("subnetHostsOnlyForSmallPrivateNetworks", subnetHostsOnlyForSmallPrivateNetworks),
    ("parsesNetworkQualityJSON", parsesNetworkQualityJSON),
    ("axisTicksLandOnRoundNumbersOfOneUnit", axisTicksLandOnRoundNumbersOfOneUnit),
    ("storeSumsHourlyUsageByAppDayAndHour", storeSumsHourlyUsageByAppDayAndHour),
    ("storeUpgradesDailyRowsWithoutLosingBytes", storeUpgradesDailyRowsWithoutLosingBytes),
    ("storeKeepsTheHighestPeakPerHour", storeKeepsTheHighestPeakPerHour),
    ("storeTracksDevicesAndLabels", storeTracksDevicesAndLabels),
    ("storeKeepsSpeedTestsNewestFirst", storeKeepsSpeedTestsNewestFirst),
    ("storeRemembersTheLatestAppPath", storeRemembersTheLatestAppPath),
    ("storeMergesAppsRenamedByTheNamingRule", storeMergesAppsRenamedByTheNamingRule),
    ("storeKeepsCostlyUsageSeparately", storeKeepsCostlyUsageSeparately),
    ("storeSavesBudgetsAndWhenTheyAlerted", storeSavesBudgetsAndWhenTheyAlerted),
    ("storeUpgradesVersionTwoWithoutLosingRows", storeUpgradesVersionTwoWithoutLosingRows),
    ("storeWritesWhileAnotherConnectionReads", storeWritesWhileAnotherConnectionReads),
    ("budgetsAlertOncePerPeriod", budgetsAlertOncePerPeriod),
    ("insightsSayWhenThereIsNoData", insightsSayWhenThereIsNoData),
    ("insightsCompareCompletedWeeks", insightsCompareCompletedWeeks),
    ("insightsForecastTheMonth", insightsForecastTheMonth),
    ("insightsNameTheTopAppToday", insightsNameTheTopAppToday),
    ("insightsFindTheBusiestHour", insightsFindTheBusiestHour),
    ("insightsSpotUploadHeavyApps", insightsSpotUploadHeavyApps),
    ("insightsCountNewDevices", insightsCountNewDevices),
]
if CommandLine.arguments.contains("live") {
    tests.append(("interfaceCountersSeeARealDownload", interfaceCountersSeeARealDownload))
}
for (name, test) in tests {
    let before = failures
    do { try test() } catch {
        failures += 1
        print("THREW \(error)")
    }
    print(failures == before ? "ok   \(name)" : "FAIL \(name)")
}
print(failures == 0 ? "All \(tests.count) checks passed" : "\(failures) failures")
exit(failures == 0 ? 0 : 1)
