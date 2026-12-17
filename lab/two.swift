// two.swift: lab only. Two programs, one inside the other. The big one plays and has no sentence about the microphone. The small one has it,
// listens, and sends what it hears to the big one through a socket. Info.plist says which one this is (LabRole), where to write (LabLog), where
// the socket lies (LabSock) and how the big one starts the small one (LabHow: "open" through macOS, "alone" by itself, but so that the small
// one answers for itself when macOS wants to know who is asking).
import AVFoundation
import AppKit
import AudioToolbox
import Darwin

let info = Bundle.main.infoDictionary!
let role = info["LabRole"] as! String
let how = info["LabHow"] as! String
let sock = info["LabSock"] as! String
let log = FileHandle(forWritingAtPath: info["LabLog"] as! String)!
let begun = Date()
let writing = NSLock()
func say(_ what: String) {
    writing.lock()
    log.seekToEndOfFile()
    log.write("\(Int(Date().timeIntervalSince(begun) * 1000)) ms \(role): \(what)\n".data(using: .utf8)!)
    writing.unlock()
}

var base = mach_timebase_info_data_t()
mach_timebase_info(&base)
func ms(_ from: UInt64, _ to: UInt64) -> Double {
    (Double(to) - Double(from)) * Double(base.numer) / Double(base.denom) / 1_000_000
}

func address(_ use: (UnsafePointer<sockaddr>, socklen_t) -> Int32) -> Int32 {
    var at = sockaddr_un()
    at.sun_family = sa_family_t(AF_UNIX)
    withUnsafeMutableBytes(of: &at.sun_path) { $0.copyBytes(from: Array(sock.utf8.prefix(100))) }
    let size = socklen_t(MemoryLayout<sockaddr_un>.size)
    return withUnsafePointer(to: &at) { $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { use($0, size) } }
}

// The big one -------------------------------------------------------------------------------------------------------------------------------
var blocks = 0
var phase = 0.0
func play() {
    var what = AudioComponentDescription(componentType: kAudioUnitType_Output, componentSubType: kAudioUnitSubType_DefaultOutput,
                                         componentManufacturer: kAudioUnitManufacturer_Apple, componentFlags: 0, componentFlagsMask: 0)
    var unit: AudioUnit?
    say("new \(AudioComponentInstanceNew(AudioComponentFindNext(nil, &what)!, &unit))")
    var call = AURenderCallbackStruct(inputProc: { _, _, _, _, frames, data in
        for buffer in UnsafeMutableAudioBufferListPointer(data!) {
            let x = buffer.mData!.assumingMemoryBound(to: Float.self)
            for i in 0..<Int(frames) { x[i] = Float(0.1 * sin(phase + Double(i) * 0.06)) }
        }
        phase += Double(frames) * 0.06
        blocks += 1
        return 0
    }, inputProcRefCon: nil)
    AudioUnitSetProperty(unit!, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, 0, &call, UInt32(MemoryLayout.size(ofValue: call)))
    say("initialize \(AudioUnitInitialize(unit!)), start \(AudioOutputUnitStart(unit!))")
}

func read(_ line: Int32, _ count: Int) -> [UInt8]? {
    var all = [UInt8](repeating: 0, count: count)
    var got = 0
    while got < count {
        let n = all.withUnsafeMutableBytes { Darwin.read(line, $0.baseAddress! + got, count - got) }
        if n <= 0 { return nil }
        got += n
    }
    return all
}

var opened = mach_absolute_time()
/// Takes what the small one sends, until it's gone.
func hear(_ door: Int32) {
    let line = accept(door, nil, nil)
    say("the small one is on the line, \(Int(ms(opened, mach_absolute_time()))) ms after it was opened")
    var hops: [Double] = [], whole: [Double] = [], frames = 0, gaps = 0, next = UInt64(0), peak = Float(0)
    while let head = read(line, 32) {
        let h = head.withUnsafeBytes { Array($0.bindMemory(to: UInt64.self)) }
        guard let body = read(line, Int(h[3]) * 4) else { break }
        let now = mach_absolute_time()
        if frames == 0 { say("its first sound is here, \(Int(ms(opened, now))) ms after it was opened, \(h[3]) frames at a time") }
        if h[0] != next { gaps += 1 }
        next = h[0] + 1
        hops.append(ms(h[2], now))
        whole.append(ms(h[1], now))
        frames += Int(h[3])
        peak = body.withUnsafeBytes { $0.bindMemory(to: Float.self).reduce(peak) { max($0, abs($1)) } }
    }
    close(line)
    let sorted = { (x: [Double]) in x.sorted() }
    func at(_ x: [Double], _ part: Double) -> String { x.isEmpty ? "-" : String(format: "%.2f", x[min(x.count - 1, Int(Double(x.count) * part))]) }
    let (a, b) = (sorted(hops), sorted(whole))
    say("the small one is gone; \(frames) frames came, \(gaps) gaps, loudest \(peak); on the way: middle \(at(a, 0.5)) ms, 99 of 100 \(at(a, 0.99)), "
        + "worst \(at(a, 1)); from the microphone to here: middle \(at(b, 0.5)) ms, 99 of 100 \(at(b, 0.99)), worst \(at(b, 1))")
}

func openTheSmallOne() {
    let inner = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/Listener.app")
    opened = mach_absolute_time()
    say("opens the small one (\(how)); \(blocks) blocks played so far")
    if how == "alone" {
        let path = inner.appendingPathComponent("Contents/MacOS/two").path
        typealias Alone = @convention(c) (UnsafeMutablePointer<posix_spawnattr_t?>, Int32) -> Int32
        guard let call = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "responsibility_spawnattrs_setdisclaim") else { return say("this macOS doesn't know the call") }
        var wish: posix_spawnattr_t?
        posix_spawnattr_init(&wish)
        say("it answers for itself: \(unsafeBitCast(call, to: Alone.self)(&wish, 1))")
        var pid = pid_t(0)
        var words: [UnsafeMutablePointer<CChar>?] = [strdup(path), nil]
        say("started: \(posix_spawn(&pid, path, nil, &wish, &words, environ))")
        let child = pid
        Thread.detachNewThread {
            var end = Int32(0)
            waitpid(child, &end, 0)
            say("the small one ended: code \((end >> 8) & 255), signal \(end & 127)")
        }
        return
    }
    let wish = NSWorkspace.OpenConfiguration()
    wish.activates = false
    wish.addsToRecentItems = false
    NSWorkspace.shared.openApplication(at: inner, configuration: wish) { app, error in
        say("macOS opened it: \(app != nil) \(error.map { "\($0)" } ?? "")")
    }
}

// The small one -----------------------------------------------------------------------------------------------------------------------------
let engine = AVAudioEngine()
var count = UInt64(0)
func listenAndSend() {
    say("whether it may listen is \(AVCaptureDevice.authorizationStatus(for: .audio).rawValue) (0: nobody was asked, 2: no, 3: yes)")
    AVCaptureDevice.requestAccess(for: .audio) { given in
        say("may listen: \(given)")
        if !given { exit(0) }
        let line = socket(AF_UNIX, SOCK_STREAM, 0)
        if address({ connect(line, $0, $1) }) != 0 {
            say("nobody is on the line: \(errno)")
            exit(1)
        }
        let form = engine.inputNode.outputFormat(forBus: 0)
        let sink = AVAudioSinkNode { time, frames, data in
            var head: [UInt64] = [count, time.pointee.mHostTime, mach_absolute_time(), UInt64(frames)]
            let sent = write(line, &head, 32)
            let one = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: data))[0]
            // (each block says its number and then its sound: nobody is left on the line, and this one goes too)
            if sent != 32 || write(line, one.mData!, Int(frames) * 4) != Int(frames) * 4 { exit(0) }
            count += 1
            return 0
        }
        engine.attach(sink)
        engine.connect(engine.inputNode, to: sink, format: form)
        do { try engine.start(); say("listens: \(form)") } catch { say("can't listen: \(error)"); exit(1) }
    }
}

signal(SIGPIPE, SIG_IGN)
DispatchQueue.global().async {
    if role == "small" { return listenAndSend() }
    play()
    let door = socket(AF_UNIX, SOCK_STREAM, 0)
    say("the socket: \(address({ bind(door, $0, $1) })), \(listen(door, 1))")
    Thread.detachNewThread {
        while true {
            Thread.sleep(forTimeInterval: 2)
            say("\(blocks) blocks played")
        }
    }
    Thread.sleep(forTimeInterval: 6)
    openTheSmallOne()
    hear(door)
    // (it was killed: a moment later it's needed again)
    Thread.sleep(forTimeInterval: 3)
    openTheSmallOne()
    hear(door)
}
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
app.run()
