// asks.swift: lab only. Which ways to play on an output that has inputs too make a Mac ask for the microphone?
// The app's Info.plist says the way (PatinaWay) and where to write what happens (PatinaLog).
import AudioToolbox
import CoreAudio
import Foundation

let info = Bundle.main.infoDictionary!
let way = info["PatinaWay"] as! String
let log = FileHandle(forWritingAtPath: info["PatinaLog"] as! String)!
let begin = Date()
func say(_ what: String) {
    log.write("\(Int(Date().timeIntervalSince(begin) * 1000)) ms \(what)\n".data(using: .utf8)!)
}
func check(_ what: String, _ status: OSStatus) { say("\(what): \(status)") }

var blocks = 0
func output() -> AudioDeviceID {
    var at = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultOutputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: 0)
    var id = AudioDeviceID(0), size = UInt32(4)
    check("default output", AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &at, 0, nil, &size, &id))
    return id
}
func streams(_ device: AudioDeviceID, _ scope: AudioObjectPropertyScope) -> Int {
    var at = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyStreams, mScope: scope, mElement: 0)
    var size = UInt32(0)
    AudioObjectGetPropertyDataSize(device, &at, 0, nil, &size)
    return Int(size) / MemoryLayout<AudioStreamID>.size
}
DispatchQueue.global().async {
    var device = output()
    say("it has \(streams(device, kAudioObjectPropertyScopeInput)) in, \(streams(device, kAudioObjectPropertyScopeOutput)) out")
    if way.hasPrefix("unit") || way.hasPrefix("hal") {
        // As cpal does it, and in other orders
        let sub = way.hasPrefix("hal") ? kAudioUnitSubType_HALOutput : kAudioUnitSubType_DefaultOutput
        var what = AudioComponentDescription(componentType: kAudioUnitType_Output, componentSubType: sub,
                                             componentManufacturer: kAudioUnitManufacturer_Apple, componentFlags: 0, componentFlagsMask: 0)
        var unit: AudioUnit?
        check("new", AudioComponentInstanceNew(AudioComponentFindNext(nil, &what)!, &unit))
        let u = unit!
        if !way.contains("late") { check("initialize", AudioUnitInitialize(u)) }
        if way.contains("off") {
            var off = UInt32(0)
            check("input off", AudioUnitSetProperty(u, kAudioOutputUnitProperty_EnableIO, kAudioUnitScope_Input, 1, &off, 4))
        }
        if !way.contains("own") {
            check("device", AudioUnitSetProperty(u, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &device, 4))
        }
        var call = AURenderCallbackStruct(inputProc: { _, _, _, _, _, data in
            for buffer in UnsafeMutableAudioBufferListPointer(data!) { memset(buffer.mData!, 0, Int(buffer.mDataByteSize)) }
            blocks += 1
            return 0
        }, inputProcRefCon: nil)
        check("callback", AudioUnitSetProperty(u, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, 0, &call, UInt32(MemoryLayout.size(ofValue: call))))
        if way.contains("late") { check("initialize", AudioUnitInitialize(u)) }
        check("start", AudioOutputUnitStart(u))
    } else {
        var proc: AudioDeviceIOProcID?
        check("proc", AudioDeviceCreateIOProcID(device, { _, _, _, _, data, _, _ in
            for buffer in UnsafeMutableAudioBufferListPointer(data) { memset(buffer.mData!, 0, Int(buffer.mDataByteSize)) }
            blocks += 1
            return 0
        }, nil, &proc))
        if way.contains("off") {
            let n = streams(device, kAudioObjectPropertyScopeInput)
            let size = MemoryLayout<AudioHardwareIOProcStreamUsage>.size + max(0, n - 1) * 4
            let usage = UnsafeMutableRawPointer.allocate(byteCount: size, alignment: 8)
            memset(usage, 0, size)
            let head = usage.assumingMemoryBound(to: AudioHardwareIOProcStreamUsage.self)
            head.pointee.mIOProc = unsafeBitCast(proc!, to: UnsafeMutableRawPointer.self)
            head.pointee.mNumberStreams = UInt32(n)
            var at = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyIOProcStreamUsage, mScope: kAudioObjectPropertyScopeInput, mElement: 0)
            check("streams off", AudioObjectSetPropertyData(device, &at, 0, nil, UInt32(size), usage))
        }
        check("start", AudioDeviceStart(device, proc))
    }
    Thread.sleep(forTimeInterval: 1)
    say("\(blocks) blocks in a second")
    if way.contains("then-ear") { return }
}
RunLoop.main.run()
