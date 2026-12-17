// camera.swift: lab only. The windows of one program, the pointer over them and that program's sound, as they are, into a
// film. Nothing else of the screen can get in: no Dock, no menu, no dialog.
//   camera OUT.mov PID FPS CODEC X Y WIDE HIGH PIXELS_WIDE PIXELS_HIGH     until a line (or the end) comes on stdin
// All times are the Mac's own clock (mach_absolute_time), the same as Python's time.monotonic() and the window's log.
import AppKit
import AVFoundation
import ScreenCaptureKit

setbuf(stdout, nil)
let words = CommandLine.arguments
let n = words.dropFirst(5).compactMap(Double.init)
_ = NSApplication.shared

final class Camera: NSObject, SCStreamOutput, SCStreamDelegate {
    let writer: AVAssetWriter
    let picture: AVAssetWriterInput
    let sound: AVAssetWriterInput
    var from: CMTime?
    var last = 0.0
    var gaps: [Double] = []
    var frames = 0, idle = 0, late = 0, sounds = 0, lateSounds = 0

    init(_ out: URL, _ codec: String, _ wide: Int, _ high: Int) throws {
        writer = try AVAssetWriter(outputURL: out, fileType: .mov)
        let codecs: [String: AVVideoCodecType] = ["h264": .h264, "hevc": .hevc, "prores": .proRes422, "jpeg": .jpeg]
        var how: [String: Any] = [AVVideoCodecKey: codecs[codec]!, AVVideoWidthKey: wide, AVVideoHeightKey: high]
        if codec == "h264" || codec == "hevc" {
            how[AVVideoCompressionPropertiesKey] = [AVVideoAverageBitRateKey: 40_000_000, AVVideoMaxKeyFrameIntervalKey: 60,
                                                    AVVideoAllowFrameReorderingKey: false] as [String: Any]
        }
        if codec == "jpeg" { how[AVVideoCompressionPropertiesKey] = [AVVideoQualityKey: 0.95] }
        picture = AVAssetWriterInput(mediaType: .video, outputSettings: how)
        sound = AVAssetWriterInput(mediaType: .audio, outputSettings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 48000, AVNumberOfChannelsKey: 2, AVLinearPCMBitDepthKey: 24,
            AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsNonInterleaved: false,
        ])
        for input in [picture, sound] {
            input.expectsMediaDataInRealTime = true
            writer.add(input)
        }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard buffer.isValid else { return }
        let at = buffer.presentationTimeStamp
        if type == .audio {
            guard let from, at >= from else { return }
            if sound.isReadyForMoreMediaData { sound.append(buffer); sounds += buffer.numSamples } else { lateSounds += 1 }
            return
        }
        let about = CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]]
        guard let raw = about?.first?[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete else { idle += 1; return }
        if from == nil {
            from = at
            writer.startSession(atSourceTime: at)
            print("began \(at.seconds)")
        } else {
            gaps.append(at.seconds - last)
        }
        last = at.seconds
        if picture.isReadyForMoreMediaData { picture.append(buffer); frames += 1 } else { late += 1 }
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) { print("STOPPED: \(error)") }
}

Task {
    do {
        let there = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let display = there.displays.first, let app = there.applications.first(where: { $0.processID == Int32(words[2]) }) else {
            print("NO CAMERA: \(there.displays.count) screens, and nobody is \(words[2])")
            exit(1)
        }
        let how = SCStreamConfiguration()
        how.sourceRect = CGRect(x: n[0], y: n[1], width: n[2], height: n[3])
        (how.width, how.height) = (Int(n[4]), Int(n[5]))
        how.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(words[3])!)
        how.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        how.colorMatrix = kCVImageBufferYCbCrMatrix_ITU_R_709_2
        how.colorSpaceName = CGColorSpace.sRGB
        how.showsCursor = true
        how.queueDepth = 8
        how.capturesAudio = true
        how.sampleRate = 48000
        how.channelCount = 2
        let camera = try Camera(URL(fileURLWithPath: words[1]), words[4], how.width, how.height)
        guard camera.writer.startWriting() else { print("NO FILM: \(String(describing: camera.writer.error))"); exit(1) }
        let filter = SCContentFilter(display: display, including: [app], exceptingWindows: [])
        let stream = SCStream(filter: filter, configuration: how, delegate: camera)
        let queue = DispatchQueue(label: "film", qos: .userInteractive)
        try stream.addStreamOutput(camera, type: .screen, sampleHandlerQueue: queue)
        try stream.addStreamOutput(camera, type: .audio, sampleHandlerQueue: queue)
        try await stream.startCapture()
        print("films")
        DispatchQueue.global().async {
            _ = readLine()
            Task {
                try? await stream.stopCapture()
                queue.sync {
                    camera.picture.markAsFinished()
                    camera.sound.markAsFinished()
                }
                await camera.writer.finishWriting()
                let g = camera.gaps.sorted(), sum = g.reduce(0, +)
                if g.count > 10 {
                    print(String(format: "%d pictures in %.2f s, %.1f a second; from one to the next: middle %.1f ms, 95 of 100 under %.1f, longest %.1f",
                                 camera.frames, sum, Double(g.count) / sum, 1000 * g[g.count / 2], 1000 * g[g.count * 95 / 100], 1000 * g.last!))
                }
                print("not new: \(camera.idle), came too fast for the file: \(camera.late); sound \(Double(camera.sounds) / 48000) s, lost \(camera.lateSounds)")
                print("the file: \(camera.writer.status == .completed ? "whole" : "BROKEN \(String(describing: camera.writer.error))")")
                exit(camera.writer.status == .completed ? 0 : 1)
            }
        }
    } catch {
        print("NO CAMERA: \(error)")
        exit(1)
    }
}
dispatchMain()
