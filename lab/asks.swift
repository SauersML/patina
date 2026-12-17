// asks.swift: lab only. Which ways to play on an output that has inputs too make a Mac ask for the microphone?
// The app's Info.plist says the way (PatinaWay) and where to write what happens (PatinaLog).
import AVFoundation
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
/// A device of our own that is only the output half of this one.
func half(_ device: AudioDeviceID) -> AudioDeviceID {
    var at = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyDeviceUID, mScope: kAudioObjectPropertyScopeGlobal, mElement: 0)
    var uid: Unmanaged<CFString>?
    var size = UInt32(MemoryLayout<CFString?>.size)
    check("its name", AudioObjectGetPropertyData(device, &at, 0, nil, &size, &uid))
    let sub: [String: Any] = [kAudioSubDeviceUIDKey: uid!.takeRetainedValue() as String, kAudioSubDeviceInputChannelsKey: 0]
    let whole: [String: Any] = [kAudioAggregateDeviceUIDKey: "lab.patina.half", kAudioAggregateDeviceNameKey: "Half",
                                kAudioAggregateDeviceIsPrivateKey: 1, kAudioAggregateDeviceSubDeviceListKey: [sub]]
    var made = AudioDeviceID(0)
    check("half", AudioHardwareCreateAggregateDevice(whole as CFDictionary, &made))
    say("the half has \(streams(made, kAudioObjectPropertyScopeInput)) in, \(streams(made, kAudioObjectPropertyScopeOutput)) out")
    return made
}
var engine: AVAudioEngine?
DispatchQueue.global().async {
    if way == "nothing" { return say("nothing done") }
    if way.hasPrefix("states") {
        // what the system says about the microphone, before and after somebody has answered
        let state = { AVCaptureDevice.authorizationStatus(for: .audio).rawValue }
        if way.contains("looked") { say("state \(state())") }
        var what = AudioComponentDescription(componentType: kAudioUnitType_Output, componentSubType: kAudioUnitSubType_DefaultOutput,
                                             componentManufacturer: kAudioUnitManufacturer_Apple, componentFlags: 0, componentFlagsMask: 0)
        var unit: AudioComponentInstance?
        check("unit", AudioComponentInstanceNew(AudioComponentFindNext(nil, &what)!, &unit))
        say("state \(state())")
        Thread.sleep(forTimeInterval: 0.5)
        say("state \(state())")
        AVCaptureDevice.requestAccess(for: .audio) { given in say("asked itself: \(given), state \(state())") }
        return
    }
    var device = output()
    if !way.contains("blind") {
        say("it has \(streams(device, kAudioObjectPropertyScopeInput)) in, \(streams(device, kAudioObjectPropertyScopeOutput)) out")
    }
    if way == "look" { return }
    if way.contains("mute") {
        // (macOS then gives this program no sound from any input)
        var at = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyProcessInputMute, mScope: kAudioObjectPropertyScopeGlobal, mElement: 0)
        var on = UInt32(1)
        check("mute", AudioObjectSetPropertyData(AudioObjectID(kAudioObjectSystemObject), &at, 0, nil, 4, &on))
    }
    if way.hasPrefix("queue") {
        var form = AudioStreamBasicDescription(mSampleRate: 48000, mFormatID: kAudioFormatLinearPCM, mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
                                               mBytesPerPacket: 8, mFramesPerPacket: 1, mBytesPerFrame: 8, mChannelsPerFrame: 2, mBitsPerChannel: 32, mReserved: 0)
        var queue: AudioQueueRef?
        let fill: AudioQueueOutputCallback = { _, queue, buffer in
            memset(buffer.pointee.mAudioData, 0, 4096)
            buffer.pointee.mAudioDataByteSize = 4096
            AudioQueueEnqueueBuffer(queue, buffer, 0, nil)
            blocks += 1
        }
        check("queue", AudioQueueNewOutput(&form, fill, nil, nil, nil, 0, &queue))
        for _ in 0..<3 {
            var buffer: AudioQueueBufferRef?
            AudioQueueAllocateBuffer(queue!, 4096, &buffer)
            fill(nil, queue!, buffer!)
        }
        blocks = 0
        check("start", AudioQueueStart(queue!, nil))
    } else if way.hasPrefix("engine") {
        let made = AVAudioEngine()
        engine = made
        let quiet = AVAudioSourceNode { _, _, _, data in
            for buffer in UnsafeMutableAudioBufferListPointer(data) { memset(buffer.mData!, 0, Int(buffer.mDataByteSize)) }
            blocks += 1
            return 0
        }
        made.attach(quiet)
        made.connect(quiet, to: made.mainMixerNode, format: nil)
        do { try made.start(); say("start: 0") } catch { say("start: \(error)") }
    } else if way.contains("unit") || way.hasPrefix("hal") || way.hasPrefix("aggregate") {
        if way.hasPrefix("aggregate") { device = half(device) }
        // As cpal does it, and in other orders
        let sub = !way.contains("unit") ? kAudioUnitSubType_HALOutput : kAudioUnitSubType_DefaultOutput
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
            say("which streams")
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
