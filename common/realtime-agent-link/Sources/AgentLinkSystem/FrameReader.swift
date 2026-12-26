import AgentLink
import CoreMedia
import Foundation

/// Makes samples that the system can show out of the frames of a connection.
public struct FrameReader {
    /// The format of the last key frame.
    private var format: CMVideoFormatDescription?
    private var parameterSets: [Data] = []

    public init() {}

    /// The picture's size in pixels, once the first key frame came.
    public var size: CGSize? {
        format.map {
            let size = CMVideoFormatDescriptionGetDimensions($0)
            return CGSize(width: Int(size.width), height: Int(size.height))
        }
    }

    /// The frame as a sample to be shown at once; nil when it cannot be made into one, as before
    /// the first key frame.
    public mutating func sample(_ frame: VideoFrame) -> CMSampleBuffer? {
        if frame.isKey, frame.parameterSets != parameterSets {
            format = FrameReader.format(frame)
            parameterSets = frame.parameterSets
        }
        guard let format, let block = FrameReader.block(frame.units) else { return nil }
        var made: CMSampleBuffer?
        var length = frame.units.count
        var timing = CMSampleTimingInfo(duration: .invalid, presentationTimeStamp: .zero, decodeTimeStamp: .invalid)
        CMSampleBufferCreateReady(
            allocator: nil, dataBuffer: block, formatDescription: format, sampleCount: 1, sampleTimingEntryCount: 1,
            sampleTimingArray: &timing, sampleSizeEntryCount: 1, sampleSizeArray: &length, sampleBufferOut: &made)
        guard let sample = made,
            let notes = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true) as NSArray?,
            let note = notes.firstObject as? NSMutableDictionary
        else { return nil }
        note[kCMSampleAttachmentKey_DisplayImmediately as String] = true
        note[kCMSampleAttachmentKey_NotSync as String] = !frame.isKey
        return sample
    }

    private static func format(_ frame: VideoFrame) -> CMVideoFormatDescription? {
        guard !frame.parameterSets.isEmpty, frame.parameterSets.allSatisfy({ !$0.isEmpty }) else { return nil }
        let sizes = frame.parameterSets.map(\.count)
        var format: CMVideoFormatDescription?
        frame.parameterSets.flatMap { [UInt8]($0) }.withUnsafeBufferPointer { bytes in
            var next = bytes.baseAddress!  // there is at least one set, with bytes
            let sets = sizes.map { size in
                defer { next += size }
                return next
            }
            switch frame.codec {
            case .h264:
                CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: nil, parameterSetCount: sets.count, parameterSetPointers: sets, parameterSetSizes: sizes,
                    nalUnitHeaderLength: 4, formatDescriptionOut: &format)
            case .hevc:
                CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                    allocator: nil, parameterSetCount: sets.count, parameterSetPointers: sets, parameterSetSizes: sizes,
                    nalUnitHeaderLength: 4, extensions: nil, formatDescriptionOut: &format)
            }
        }
        return format
    }

    /// The bytes in memory of the system's own.
    private static func block(_ bytes: Data) -> CMBlockBuffer? {
        var block: CMBlockBuffer?
        CMBlockBufferCreateWithMemoryBlock(
            allocator: nil, memoryBlock: nil, blockLength: bytes.count, blockAllocator: nil, customBlockSource: nil,
            offsetToData: 0, dataLength: bytes.count, flags: kCMBlockBufferAssureMemoryNowFlag, blockBufferOut: &block)
        guard let block else { return nil }
        let status = bytes.withUnsafeBytes {
            CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: bytes.count)
        }
        return status == noErr ? block : nil
    }
}
