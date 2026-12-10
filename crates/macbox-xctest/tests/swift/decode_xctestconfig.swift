// Decode an .xctestconfiguration with Foundation's NSKeyedUnarchiver (macOS).
// XCTest's private classes are replaced by stand-ins that read every key the
// way XCTestConfiguration is expected to (decodeBool / decodeInteger /
// decodeObject), and print one "key = value" line per field.
//   swift decode_xctestconfig.swift FILE
import Foundation

@objc(MBXCTCapabilities) final class Caps: NSObject, NSCoding {
  let dict: NSDictionary?
  init?(coder c: NSCoder) { dict = c.decodeObject(forKey: "capabilities-dictionary") as? NSDictionary }
  func encode(with c: NSCoder) {}
}

let boolKeys = ["disablePerformanceMetrics", "emitOSLogs", "gatherLocalizableStringsData",
  "initializeForUITesting", "reportActivities", "reportResultsToIDE", "testTimeoutsEnabled",
  "testsDrivenByIDE", "testsMustRunOnMainThread", "treatMissingBaselinesAsFailures"]
let intKeys = ["systemAttachmentLifetime", "userAttachmentLifetime", "testExecutionOrdering",
  "preferredScreenCaptureFormat"]
let objKeys = ["formatVersion", "testBundleURL", "sessionIdentifier", "productModuleName",
  "targetApplicationBundleID", "targetApplicationPath", "targetApplicationArguments",
  "targetApplicationEnvironment", "testApplicationDependencies", "automationFrameworkPath",
  "aggregateStatisticsBeforeCrash", "defaultTestExecutionTimeAllowance",
  "maximumTestExecutionTimeAllowance", "randomExecutionOrderingSeed", "testsToRun", "testsToSkip",
  "baselineFileURL", "baselineFileRelativePath", "testBundleRelativePath",
  "testApplicationUserOverrides", "IDECapabilities"]

func show(_ v: Any?) -> String {
  switch v {
  case nil: return "nil"
  case let u as NSUUID: return "NSUUID(\(u.uuidString))"
  case let u as NSURL: return "NSURL(\(u.absoluteString ?? "?"), isFileURL=\(u.isFileURL), path=\(u.path ?? "?"))"
  case let c as Caps:
    let keys = (c.dict?.allKeys as? [String] ?? []).sorted()
    return "XCTCapabilities(\(keys.map { "\($0)=\(c.dict![$0]!)" }.joined(separator: ", ")))"
  case let s as NSSet: return "NSSet(\((s.allObjects as? [String] ?? []).sorted()))"
  case let a as NSArray: return "\(type(of: a))(\(a))".replacingOccurrences(of: "\n", with: " ")
  case let d as NSDictionary: return "\(type(of: d))(count=\(d.count))"
  case let n as NSNumber: return "NSNumber(\(n))"
  case let s as String: return "NSString(\(s))"
  default: return "\(type(of: v!))"
  }
}

@objc(MBXCTestConfiguration) final class Config: NSObject, NSCoding {
  init?(coder c: NSCoder) {
    super.init()
    for k in boolKeys { print("\(k) = bool(\(c.containsValue(forKey: k) ? String(c.decodeBool(forKey: k)) : "absent"))") }
    for k in intKeys { print("\(k) = int(\(c.containsValue(forKey: k) ? String(c.decodeInteger(forKey: k)) : "absent"))") }
    for k in objKeys { print("\(k) = \(c.containsValue(forKey: k) ? show(c.decodeObject(forKey: k)) : "absent")") }
  }
  func encode(with c: NSCoder) {}
}

let data = try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))
let u = try NSKeyedUnarchiver(forReadingFrom: data)
u.requiresSecureCoding = false
u.setClass(Config.self, forClassName: "XCTestConfiguration")
u.setClass(Caps.self, forClassName: "XCTCapabilities")
guard let root = u.decodeObject(forKey: NSKeyedArchiveRootObjectKey) else {
  FileHandle.standardError.write("decode failed: \(String(describing: u.error))\n".data(using: .utf8)!)
  exit(1)
}
print("root = \(type(of: root))")
