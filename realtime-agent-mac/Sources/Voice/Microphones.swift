import CoreAudio
import Foundation
import ShellProtocol

/// A microphone of this Mac: what the system knows it by, and what its sound settings call it.
public struct Microphone: Equatable, Sendable {
    public let id: String
    public let name: String
    /// It is the one the sound settings choose, which is the one the app opens (`MicrophoneSource`).
    public let inUse: Bool
}

/// The microphones there are, and the choice among them: the system's own, as in its sound settings.
public enum Microphones {
    /// Those that are connected.
    public static func all() -> [Microphone] {
        let usual = Microphones.usual()
        return devices().filter(hears).compactMap { device in
            guard let id = text(device, kAudioDevicePropertyDeviceUID), let name = text(device, kAudioObjectPropertyName)
            else { return nil }
            return Microphone(id: id, name: name, inUse: device == usual)
        }
    }

    /// Makes that one the system's input. Throws `VoiceError` when it is gone, or the system refuses.
    public static func choose(_ id: String) throws {
        guard var device = devices().first(where: { text($0, kAudioDevicePropertyDeviceUID) == id }) else {
            throw VoiceError(.words("sound.no_microphone"))
        }
        var place = address(kAudioHardwarePropertyDefaultInputDevice)
        let size = UInt32(MemoryLayout<AudioObjectID>.size)
        let status = AudioObjectSetPropertyData(AudioObjectID(kAudioObjectSystemObject), &place, 0, nil, size, &device)
        guard status == noErr else {
            throw VoiceError(.words("sound.not_started", ["why": "CoreAudio \(status)"]))
        }
    }

    private static func address(
        _ selector: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal
    ) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
    }

    private static func devices() -> [AudioObjectID] {
        let system = AudioObjectID(kAudioObjectSystemObject)
        var place = address(kAudioHardwarePropertyDevices)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(system, &place, 0, nil, &size) == noErr else { return [] }
        var all = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(system, &place, 0, nil, &size, &all) == noErr else { return [] }
        return all
    }

    /// The one that the sound settings choose; nil where there is none.
    static func usual() -> AudioObjectID? {
        var place = address(kAudioHardwarePropertyDefaultInputDevice)
        var device = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        let system = AudioObjectID(kAudioObjectSystemObject)
        guard AudioObjectGetPropertyData(system, &place, 0, nil, &size, &device) == noErr else { return nil }
        return device == AudioObjectID(kAudioObjectUnknown) ? nil : device
    }

    /// It has an input, and the sound settings show it: the system makes devices of its own that they do not.
    private static func hears(_ device: AudioObjectID) -> Bool {
        var streams = address(kAudioDevicePropertyStreams, kAudioDevicePropertyScopeInput)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(device, &streams, 0, nil, &size) == noErr, size > 0 else { return false }
        var hidden = address(kAudioDevicePropertyIsHidden)
        var isHidden: UInt32 = 0
        size = UInt32(MemoryLayout<UInt32>.size)
        let shown = AudioObjectGetPropertyData(device, &hidden, 0, nil, &size, &isHidden) != noErr || isHidden == 0
        return shown && !isOwn(device)
    }

    /// The system puts the devices that are in use together to one for this app alone, while it plays or listens.
    private static func isOwn(_ device: AudioObjectID) -> Bool {
        var place = address(kAudioAggregateDevicePropertyComposition)
        var parts: Unmanaged<CFDictionary>?
        var size = UInt32(MemoryLayout<Unmanaged<CFDictionary>?>.size)
        guard AudioObjectGetPropertyData(device, &place, 0, nil, &size, &parts) == noErr,
            let parts = parts?.takeRetainedValue() as? [String: Any]
        else { return false }
        return parts[kAudioAggregateDeviceIsPrivateKey] as? Int == 1
    }

    private static func text(_ device: AudioObjectID, _ selector: AudioObjectPropertySelector) -> String? {
        var place = address(selector)
        var text: Unmanaged<CFString>?
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        guard AudioObjectGetPropertyData(device, &place, 0, nil, &size, &text) == noErr else { return nil }
        return text?.takeRetainedValue() as String?
    }
}
