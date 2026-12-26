import AgentLink
import CoreMedia
import CoreVideo
import Foundation
import VideoToolbox

/// Encodes pictures of the screen as H.264 with the system's encoder, one at a time, each to be
/// shown at once: no frame needs one that comes later. A key frame comes only when it is asked for;
/// nothing is lost on the connection, so none is needed in between.
public final class ScreenEncoder: @unchecked Sendable {
    /// One picture: `height` rows of `bytesPerRow` bytes from the top, a pixel of four bytes: blue,
    /// green, red and one unused.
    public struct Picture: Sendable {
        public var width: Int
        public var height: Int
        public var bytesPerRow: Int
        public var bytes: Data

        public init(width: Int, height: Int, bytesPerRow: Int, bytes: Data) {
            self.width = width
            self.height = height
            self.bytesPerRow = bytesPerRow
            self.bytes = bytes
        }
    }

    public struct Failed: Error, Equatable {
        public let step: String
        public let status: OSStatus
    }

    private let framesPerSecond: Int
    private let queue = DispatchQueue(label: "io.github.realtimeagents.link.encode", qos: .userInitiated)
    // On `queue`.
    private var session: VTCompressionSession?
    private var size = (width: 0, height: 0)
    private var rate: Int
    private var lastNumber: UInt32 = 0
    /// The next frame must be a key frame: the first, and the one after a picture that was lost.
    private var needsKey = true

    public init(framesPerSecond: Int, bitsPerSecond: Int) {
        self.framesPerSecond = framesPerSecond
        rate = bitsPerSecond
    }

    deinit {
        if let session { VTCompressionSessionInvalidate(session) }
    }

    /// From the next picture on.
    public func setRate(_ bitsPerSecond: Int) {
        queue.async { [self] in
            rate = bitsPerSecond
            if let session { VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: rate as CFNumber) }
        }
    }

    /// The picture as a frame, numbered from 1 on; nil when the encoder left it out, as it may do to
    /// keep to its bits.
    public func encode(_ picture: Picture) async throws -> VideoFrame? {
        try await withCheckedThrowingContinuation { answer in
            queue.async { answer.resume(with: Result { try self.encodeNow(picture) }) }
        }
    }

    private func encodeNow(_ picture: Picture) throws -> VideoFrame? {
        // H.264 has colour for every second pixel, so its sides are even: an odd last one is left out.
        let (width, height) = (picture.width & ~1, picture.height & ~1)
        if session == nil || size != (width, height) { try begin(width, height) }
        guard let session, let pool = VTCompressionSessionGetPixelBufferPool(session) else { throw Failed(step: "pool", status: 0) }
        var made: CVPixelBuffer?
        let status = CVPixelBufferPoolCreatePixelBuffer(nil, pool, &made)
        guard let buffer = made else { throw Failed(step: "buffer", status: status) }
        ScreenEncoder.copy(picture, to: buffer)

        let time = CMClockGetTime(CMClockGetHostTimeClock())
        let options = needsKey ? [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as [CFString: Any] as CFDictionary : nil
        let result = Encoded()
        let taken = VTCompressionSessionEncodeFrame(
            session, imageBuffer: buffer, presentationTimeStamp: time, duration: .invalid, frameProperties: options,
            infoFlagsOut: nil
        ) { status, _, sample in
            result.status = status
            result.sample = sample
        }
        guard taken == noErr else { throw Failed(step: "encode", status: taken) }
        // Its handler has run when this returns.
        VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: time)
        guard result.status == noErr else {
            needsKey = true
            throw Failed(step: "encode", status: result.status)
        }
        guard let sample = result.sample, let frame = frame(sample) else { return nil }
        needsKey = false
        lastNumber += 1
        return frame
    }

    private func begin(_ width: Int, _ height: Int) throws {
        if let session { VTCompressionSessionInvalidate(session) }
        session = nil
        // Made for one frame at a time, each wanted at once. Without it the encoder of Intel Macs keeps
        // a frame until the next comes, and when it is told not to it makes every one a key frame: 13
        // Mbit/s for a still page with one line that changes, and 0.4 with it. Apple's own chips give
        // the same bits either way; the simulator has no such encoder, and takes the usual one.
        let lowDelay = [kVTVideoEncoderSpecification_EnableLowLatencyRateControl: true] as [CFString: Any] as CFDictionary
        var made: VTCompressionSession?
        var status = noErr
        for spec in [lowDelay, nil] where made == nil {
            status = VTCompressionSessionCreate(
                allocator: nil, width: Int32(width), height: Int32(height), codecType: kCMVideoCodecType_H264,
                encoderSpecification: spec,
                imageBufferAttributes: [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA] as [CFString: Any] as CFDictionary,
                compressedDataAllocator: nil, outputCallback: nil, refcon: nil, compressionSessionOut: &made)
        }
        guard let made else { throw Failed(step: "session", status: status) }
        // A property that an encoder does not have is left at what it does by itself.
        let properties: [(CFString, CFTypeRef)] = [
            (kVTCompressionPropertyKey_RealTime, kCFBooleanTrue),
            (kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_High_AutoLevel),
            (kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse),
            (kVTCompressionPropertyKey_MaxKeyFrameInterval, Int32.max as CFNumber),
            (kVTCompressionPropertyKey_ExpectedFrameRate, framesPerSecond as CFNumber),
            (kVTCompressionPropertyKey_AverageBitRate, rate as CFNumber),
            (kVTCompressionPropertyKey_ColorPrimaries, kCMFormatDescriptionColorPrimaries_ITU_R_709_2),
            (kVTCompressionPropertyKey_TransferFunction, kCMFormatDescriptionTransferFunction_sRGB),
            (kVTCompressionPropertyKey_YCbCrMatrix, kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2),
        ]
        for (key, value) in properties { VTSessionSetProperty(made, key: key, value: value) }
        session = made
        size = (width, height)
        needsKey = true
    }

    /// What the encoder gave, as it goes to the phone.
    private func frame(_ sample: CMSampleBuffer) -> VideoFrame? {
        guard let block = CMSampleBufferGetDataBuffer(sample) else { return nil }
        let length = CMBlockBufferGetDataLength(block)
        var units = Data(count: length)
        let status = units.withUnsafeMutableBytes { bytes in
            bytes.baseAddress.map { CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: $0) }
        }
        guard status == noErr else { return nil }
        let notes = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[CFString: Any]])?.first
        let isKey = notes?[kCMSampleAttachmentKey_NotSync] as? Bool != true
        var sets: [Data] = []
        if isKey, let format = CMSampleBufferGetFormatDescription(sample) {
            var count = 0
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                format, parameterSetIndex: 0, parameterSetPointerOut: nil, parameterSetSizeOut: nil,
                parameterSetCountOut: &count, nalUnitHeaderLengthOut: nil)
            for index in 0..<count {
                var bytes: UnsafePointer<UInt8>?
                var length = 0
                CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                    format, parameterSetIndex: index, parameterSetPointerOut: &bytes, parameterSetSizeOut: &length,
                    parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil)
                if let bytes { sets.append(Data(bytes: bytes, count: length)) }
            }
        }
        return VideoFrame(codec: .h264, isKey: isKey, number: lastNumber + 1, parameterSets: sets, units: units)
    }

    private static func copy(_ picture: Picture, to buffer: CVPixelBuffer) {
        CVPixelBufferLockBaseAddress(buffer, [])
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
        let rowBytes = CVPixelBufferGetBytesPerRow(buffer)
        let base = CVPixelBufferGetBaseAddress(buffer)!  // a locked, unplanar buffer has a base address
        picture.bytes.withUnsafeBytes { bytes in
            for row in 0..<CVPixelBufferGetHeight(buffer) {
                memcpy(
                    base + row * rowBytes, bytes.baseAddress! + row * picture.bytesPerRow, CVPixelBufferGetWidth(buffer) * 4)
            }
        }
    }

    /// Filled by the encoder's handler, on a thread of its own, before the frame is waited for.
    private final class Encoded: @unchecked Sendable {
        var status: OSStatus = noErr
        var sample: CMSampleBuffer?
    }
}
