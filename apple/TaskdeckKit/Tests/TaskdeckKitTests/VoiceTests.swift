import Foundation
import Testing
@testable import TaskdeckKit

@Suite struct PauseDetectorTests {
    let start = ContinuousClock.now

    @Test func finishesAfterAPauseFollowingSpeech() {
        var detector = PauseDetector(pause: .seconds(1.5), patience: .seconds(8), now: start)
        detector.heard("call", at: start + .seconds(1))
        detector.heard("call mom at 7", at: start + .seconds(2))
        #expect(detector.decision(at: start + .seconds(3)) == .keepListening)
        #expect(detector.decision(at: start + .seconds(3.5)) == .finish("call mom at 7"))
    }

    @Test func aRepeatedGuessIsNotNewSpeech() {
        var detector = PauseDetector(pause: .seconds(1.5), now: start)
        detector.heard("milk", at: start + .seconds(1))
        detector.heard("milk ", at: start + .seconds(2))
        #expect(detector.decision(at: start + .seconds(2.5)) == .finish("milk"))
    }

    @Test func givesUpWhenNothingIsSaid() {
        var detector = PauseDetector(pause: .seconds(1.5), patience: .seconds(8), now: start)
        detector.heard("", at: start + .seconds(3))
        #expect(detector.decision(at: start + .seconds(7)) == .keepListening)
        #expect(detector.decision(at: start + .seconds(8)) == .giveUp)
    }

    @Test func aLongSentenceKeepsListening() {
        var detector = PauseDetector(pause: .seconds(1.5), patience: .seconds(4), now: start)
        for second in 1...10 { detector.heard(String(repeating: "word ", count: second), at: start + .seconds(second)) }
        #expect(detector.decision(at: start + .seconds(11)) == .keepListening)
    }
}

@Suite struct AppLinkTests {
    @Test func parsesTheDictateLink() {
        #expect(AppLink(URL(string: "taskdeck://dictate")!) == .dictate)
        #expect(AppLink(URL(string: "TASKDECK://Dictate")!) == .dictate)
        #expect(AppLink.dictate.url.absoluteString == "taskdeck://dictate")
    }

    @Test func ignoresOtherLinks() {
        #expect(AppLink(URL(string: "taskdeck://nope")!) == nil)
        #expect(AppLink(URL(string: "https://dictate")!) == nil)
    }
}

@Suite struct ServerAddressTests {
    @Test func addsHTTPSWhenNoSchemeIsTyped() throws {
        #expect(try ServerAddress.parse(" tasks.example.com ").absoluteString == "https://tasks.example.com")
    }

    @Test func allowsPlainHTTPOnlyForThisMachine() throws {
        #expect(try ServerAddress.parse("http://localhost:8080").port == 8080)
        #expect(try ServerAddress.parse("http://127.0.0.1:8080").host() == "127.0.0.1")
        #expect(throws: ServerAddress.Problem.insecure) { try ServerAddress.parse("http://tasks.example.com") }
    }

    @Test func rejectsNonsense() {
        #expect(throws: ServerAddress.Problem.invalid) { try ServerAddress.parse("ftp://tasks.example.com") }
        #expect(throws: ServerAddress.Problem.invalid) { try ServerAddress.parse("https://") }
    }
}
