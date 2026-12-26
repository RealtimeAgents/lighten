import AVFoundation
import AgentLink
import AgentLinkSystem
import SwiftUI

/// Plays the Mac's screen. Its view is one and the same all the time, so that turning the phone, or
/// a sheet over it, loses no picture.
@MainActor
final class ScreenPlayer {
    /// The picture cannot go on without a key frame.
    var onBroken: (() -> Void)?

    /// Made when it is first asked for, and not with the player: the app's model, and this with it,
    /// is made before the application is. Gesture recognizers made that early are missing among
    /// those the application knows, and the first touch on the picture would end the app.
    fileprivate private(set) lazy var zoom = makeView()
    private var reader = FrameReader()
    private var layer: AVSampleBufferDisplayLayer { zoom.picture.player }

    private func makeView() -> ZoomView {
        let zoom = ZoomView()
        // The system says so when it could not decode a frame, or took the decoder away for a while:
        // a screen that stands still sends no other frame that would show it.
        for name in [
            Notification.Name.AVSampleBufferDisplayLayerFailedToDecode,
            .AVSampleBufferDisplayLayerRequiresFlushToResumeDecodingDidChange,
        ] {
            NotificationCenter.default.addObserver(forName: name, object: zoom.picture.player, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.mend(after: name) }
            }
        }
        return zoom
    }

    /// Shows a frame; false when it cannot be shown without a key frame before it.
    func show(_ frame: VideoFrame) -> Bool {
        guard let sample = reader.sample(frame) else { return false }
        if layer.status == .failed || layer.requiresFlushToResumeDecoding {
            layer.flush()
            guard frame.isKey else { return false }
        }
        layer.enqueue(sample)
        if let size = reader.size { zoom.size = size }
        return true
    }

    func clear() {
        layer.flushAndRemoveImage()
    }

    private func mend(after name: Notification.Name) {
        // The second of them comes again once it was flushed.
        guard name == .AVSampleBufferDisplayLayerFailedToDecode || layer.requiresFlushToResumeDecoding else { return }
        layer.flush()
        onBroken?()
    }
}

/// The Mac's screen as large as it fits, to be zoomed with two fingers and moved with one.
struct ScreenView: UIViewRepresentable {
    let player: ScreenPlayer
    let onTap: () -> Void

    func makeUIView(context: Context) -> ZoomView { player.zoom }

    func updateUIView(_ view: ZoomView, context: Context) { view.onTap = onTap }
}

final class ZoomView: UIScrollView, UIScrollViewDelegate {
    fileprivate let picture = PictureView()
    var onTap: (() -> Void)?
    /// The picture's own size.
    fileprivate var size = CGSize(width: 16, height: 10) {
        didSet { if size != oldValue { fitted = .zero; setNeedsLayout() } }
    }
    /// The room in which the picture was fitted.
    private var fitted = CGSize.zero

    fileprivate init() {
        super.init(frame: .zero)
        backgroundColor = .black
        delegate = self
        maximumZoomScale = 8
        showsHorizontalScrollIndicator = false
        showsVerticalScrollIndicator = false
        contentInsetAdjustmentBehavior = .never
        addSubview(picture)
        let twice = UITapGestureRecognizer(target: self, action: #selector(tappedTwice))
        twice.numberOfTapsRequired = 2
        let once = UITapGestureRecognizer(target: self, action: #selector(tappedOnce))
        once.require(toFail: twice)
        addGestureRecognizer(twice)
        addGestureRecognizer(once)
        isAccessibilityElement = true
        accessibilityIdentifier = "screen"
        accessibilityLabel = String(localized: "Your Mac's screen")
    }

    required init?(coder: NSCoder) { fatalError("made in code only") }

    override func layoutSubviews() {
        super.layoutSubviews()
        // Not behind the camera and the round corners, which are at the sides when the phone is on one.
        let (left, right) = (safeAreaInsets.left, safeAreaInsets.right)
        let room = CGSize(width: bounds.width - left - right, height: bounds.height)
        guard room.width > 0, room.height > 0 else { return }
        // The part in the middle stays there, and as far zoomed in: the room also changes with each
        // step of the agent that is listed beside it.
        var middle: CGPoint?
        if room != fitted {
            let zoomed = zoomScale
            middle = CGPoint(
                x: (contentOffset.x + left + fitted.width / 2) / max(contentSize.width, 1),
                y: (contentOffset.y + fitted.height / 2) / max(contentSize.height, 1))
            fitted = room
            let scale = min(room.width / size.width, room.height / size.height)
            zoomScale = 1
            picture.frame = CGRect(x: 0, y: 0, width: size.width * scale, height: size.height * scale)
            contentSize = picture.frame.size
            zoomScale = zoomed
        }
        // In the middle, where it is smaller than its room.
        let side = max(0, (room.width - contentSize.width) / 2)
        let top = max(0, (room.height - contentSize.height) / 2)
        let inset = UIEdgeInsets(top: top, left: left + side, bottom: top, right: right + side)
        if contentInset != inset { contentInset = inset }
        if let middle {
            let (x, y) = (middle.x * contentSize.width - left - room.width / 2, middle.y * contentSize.height - room.height / 2)
            contentOffset = CGPoint(
                x: min(max(x, -inset.left), contentSize.width - bounds.width + inset.right),
                y: min(max(y, -inset.top), contentSize.height - bounds.height + inset.bottom))
        }
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        setNeedsLayout()
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { picture }

    @objc private func tappedOnce() { onTap?() }

    @objc private func tappedTwice(_ tap: UITapGestureRecognizer) {
        guard zoomScale == 1 else { return setZoomScale(1, animated: true) }
        let at = tap.location(in: picture)
        let part = CGSize(width: bounds.width / 3, height: bounds.height / 3)
        zoom(to: CGRect(x: at.x - part.width / 2, y: at.y - part.height / 2, width: part.width, height: part.height), animated: true)
    }
}

private final class PictureView: UIView {
    override static var layerClass: AnyClass { AVSampleBufferDisplayLayer.self }
    var player: AVSampleBufferDisplayLayer { layer as! AVSampleBufferDisplayLayer }  // as `layerClass` says
}
