import Foundation
import Testing
@testable import MacboxHostCore

@Suite struct SimctlTests {
    /// Shape of `xcrun simctl list devices -j` (abridged).
    static let listJSON = #"""
    {
      "devices" : {
        "com.apple.CoreSimulator.SimRuntime.iOS-18-2" : [
          {
            "lastBootedAt" : "2026-11-01T10:00:00Z",
            "dataPath" : "/Users/x/Library/Developer/CoreSimulator/Devices/AAAA/data",
            "dataPathSize" : 123,
            "logPath" : "/x",
            "udid" : "0F4D8F57-3A0A-4C8B-9E4C-1E5C3B8D2F10",
            "isAvailable" : true,
            "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-16-Pro",
            "state" : "Booted",
            "name" : "iPhone 16 Pro"
          }
        ],
        "com.apple.CoreSimulator.SimRuntime.watchOS-11-0" : [],
        "com.apple.CoreSimulator.SimRuntime.iOS-17-5" : [
          {
            "udid" : "7C2B4E9A-1111-2222-3333-444455556666",
            "isAvailable" : false,
            "availabilityError" : "runtime profile not found",
            "state" : "Shutdown",
            "name" : "iPhone 15"
          }
        ]
      }
    }
    """#

    @Test func parsesDeviceList() throws {
        let ds = try Simctl.parseDevices(Data(Self.listJSON.utf8))
        #expect(ds.count == 2)
        let booted = try #require(ds.first { $0.state == "Booted" })
        #expect(booted.name == "iPhone 16 Pro")
        #expect(booted.osVersion == "iOS 18.2")
        #expect(booted.deviceType == "com.apple.CoreSimulator.SimDeviceType.iPhone-16-Pro")
        #expect(booted.isAvailable)
        let old = try #require(ds.first { $0.name == "iPhone 15" })
        #expect(!old.isAvailable)
        #expect(old.deviceType == nil)
        // Wire format
        let obj = try JSONSerialization.jsonObject(with: try JSON.encode(booted)) as? [String: Any]
        #expect(obj?["os_version"] as? String == "iOS 18.2")
        #expect(obj?["is_available"] as? Bool == true)
    }

    @Test func rejectsGarbage() {
        #expect(throws: APIError.self) { try Simctl.parseDevices(Data("not json".utf8)) }
    }

    @Test func runtimeVersionAndPid() {
        #expect(Simctl.runtimeVersion("com.apple.CoreSimulator.SimRuntime.iOS-18-2") == "iOS 18.2")
        #expect(Simctl.runtimeVersion("com.apple.CoreSimulator.SimRuntime.xrOS-2-0") == "xrOS 2.0")
        #expect(Simctl.runtimeVersion("garbage") == nil)
        #expect(Simctl.parseLaunchPid("com.example.app: 4242\n") == 4242)
        #expect(Simctl.parseLaunchPid("nothing") == nil)
    }

    @Test func validation() {
        #expect(Simctl.isValidUDID("booted"))
        #expect(Simctl.isValidUDID("0F4D8F57-3A0A-4C8B-9E4C-1E5C3B8D2F10"))
        #expect(!Simctl.isValidUDID("--set"))
        #expect(!Simctl.isValidUDID("x; rm -rf /"))
        #expect(Simctl.isValidBundleId("com.example.My-App_2"))
        #expect(!Simctl.isValidBundleId("com.example app"))
        #expect(!Simctl.isValidBundleId(""))
    }

    @Test func buildsArgvAndHandlesIdempotentBoot() async throws {
        let runner = FakeRunner { args in
            if args.first == "simctl", args.dropFirst().first == "boot" {
                return ProcessResult(exitCode: 149, stderr: Data("Unable to boot device in current state: Booted".utf8))
            }
            if args.dropFirst().first == "launch" { return ProcessResult(exitCode: 0, stdout: Data("com.a.b: 77\n".utf8)) }
            if args.dropFirst().first == "list" { return ProcessResult(exitCode: 0, stdout: Data(SimctlTests.listJSON.utf8)) }
            return ProcessResult(exitCode: 0)
        }
        let s = Simctl(runner: runner)
        let udid = "0F4D8F57-3A0A-4C8B-9E4C-1E5C3B8D2F10"
        try await s.boot(udid)
        let l = try await s.launch(udid, bundleId: "com.a.b", arguments: ["-flag", "1"], terminateExisting: true)
        #expect(l.pid == 77)
        try await s.terminate(udid, bundleId: "com.a.b")
        #expect(try await s.listDevices().count == 2)
        let calls = runner.calls
        #expect(calls[0] == ["/usr/bin/xcrun", "simctl", "boot", udid])
        #expect(calls[1] == ["/usr/bin/xcrun", "simctl", "launch", "--terminate-running-process", udid, "com.a.b", "-flag", "1"])
        #expect(calls[2] == ["/usr/bin/xcrun", "simctl", "terminate", udid, "com.a.b"])
        #expect(calls[3] == ["/usr/bin/xcrun", "simctl", "list", "devices", "-j"])
    }

    @Test func mapsErrors() async throws {
        let noXcode = Simctl(runner: FakeRunner { _ in
            ProcessResult(exitCode: 72, stderr: Data("xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH".utf8))
        })
        await #expect(throws: APIError.self) { try await noXcode.listDevices() }
        do {
            _ = try await noXcode.listDevices()
        } catch let e as APIError {
            #expect(e.code == "simctl_unavailable")
            #expect(e.status == 503)
        }
        #expect(await noXcode.isAvailable() == false)

        let failing = Simctl(runner: FakeRunner { _ in ProcessResult(exitCode: 1, stderr: Data("boom".utf8)) })
        do {
            try await failing.shutdown("booted")
            Issue.record("expected error")
        } catch let e as APIError {
            #expect(e.code == "simctl_failed")
            #expect(e.status == 502)
        }
        await #expect(throws: APIError.badRequest("invalid udid")) { try await failing.boot("not-a-udid") }
        await #expect(throws: APIError.self) { try await failing.install("booted", appPath: "relative.app") }
    }
}

@Suite struct ProcessRunnerTests {
    @Test func capturesOutputAndExitCode() async throws {
        let r = try await SystemProcessRunner().run("/bin/sh", ["-c", "echo out; echo err >&2; exit 3"], timeout: .seconds(10))
        #expect(r.exitCode == 3)
        #expect(r.stdoutString == "out\n")
        #expect(r.stderrString == "err\n")
    }

    @Test func largeOutputDoesNotDeadlock() async throws {
        let r = try await SystemProcessRunner().run("/usr/bin/head", ["-c", "1000000", "/dev/zero"], timeout: .seconds(20))
        #expect(r.exitCode == 0)
        #expect(r.stdout.count == 1_000_000)
    }

    @Test func outputCap() async throws {
        let r = try await SystemProcessRunner(maxOutputBytes: 1000).run("/usr/bin/head", ["-c", "100000", "/dev/zero"], timeout: .seconds(20))
        #expect(r.stdout.count == 1000)
    }

    @Test func timesOut() async throws {
        let start = ContinuousClock.now
        do {
            _ = try await SystemProcessRunner().run("/bin/sleep", ["30"], timeout: .milliseconds(200))
            Issue.record("expected timeout")
        } catch let e as APIError {
            #expect(e.code == "timeout")
        }
        #expect(ContinuousClock.now - start < .seconds(10))
    }

    @Test func missingExecutable() async {
        await #expect(throws: APIError.self) {
            try await SystemProcessRunner().run("/nonexistent/tool", [], timeout: .seconds(5))
        }
    }
}
