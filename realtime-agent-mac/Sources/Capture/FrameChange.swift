import CoreGraphics

/// What differs between a frame and the one before it.
public enum FrameChange: Equatable, Sendable {
    /// The screen is as the previous frame showed it.
    case nothing
    /// These rectangles of the image, and nothing outside them.
    case rects([PixelRect])
    /// Not known as rectangles: any part may differ.
    case everything

    /// The most rectangles a change holds. With more, the two that are closest become the one
    /// rectangle that bounds both, until the rest fit: that says more changed than did, never
    /// less, and keeps changes in far-apart places apart.
    public static let maxRects = 16

    /// The side of the square tiles, in image pixels, that a change found from pixels is made of.
    /// A tile says at most 15 pixels more changed than did, less than the margin the core keeps
    /// around an action's target (24); a text caret takes one or two; and a 1366 x 768 image has
    /// about 4100 tiles, few enough to compare one by one.
    static let tileSide = 16

    /// The most rectangles of changed tiles joined two by two, closest first, into `maxRects`.
    /// That joining takes time that grows with the cube of their number; with more, the tiles are
    /// made twice as large until there are no more than this.
    private static let maxTileRects = 64

    /// The change of a frame with new pixels: the 16 x 16 tiles of the image in which `pixels`
    /// differ from `previous`, the picture of the frame before. Pixels are compared only inside the
    /// rectangles the stream says were redrawn (`dirtyRects`, in image pixels, widened to whole
    /// pixels and cut to the image): outside them the stream says nothing changed. A tile is
    /// whole even where it reaches past those rectangles, and cut where it reaches past the
    /// image. Tiles next to each other become one rectangle, and with too many rectangles the
    /// closest are joined (`maxRects`). Nothing when no pixel differs; everything when the stream
    /// gave no rectangle with any area in the image.
    public init(dirtyRects: [CGRect]?, pixels: FramePixels, previous: FramePixels) {
        let size = PixelSize(width: pixels.width, height: pixels.height)
        let dirty = (dirtyRects ?? []).compactMap { PixelRect(covering: $0, within: size) }
        guard !dirty.isEmpty else {
            self = .everything
            return
        }
        var side = FrameChange.tileSide
        var columns = (size.width + side - 1) / side, rows = (size.height + side - 1) / side
        // Row by row from the top, whether a pixel of the tile differs.
        var changed = [Bool](repeating: false, count: columns * rows)
        for rect in dirty {
            for row in (rect.y / side)...((rect.y + rect.height - 1) / side) {
                for column in (rect.x / side)...((rect.x + rect.width - 1) / side)
                where !changed[row * columns + column] {
                    let left = max(rect.x, column * side), right = min(rect.x + rect.width, (column + 1) * side)
                    let top = max(rect.y, row * side), bottom = min(rect.y + rect.height, (row + 1) * side)
                    changed[row * columns + column] = pixels.differs(
                        from: previous, in: PixelRect(x: left, y: top, width: right - left, height: bottom - top))
                }
            }
        }
        while true {
            // In tiles: each run of changed tiles in a row, joined with the run of the same columns
            // in the row above. A last row with nothing changed closes the rectangles still open.
            // This runs on the capture's callback, so it is one pass over the tiles: the runs of
            // both rows are in column order, and one step through those above finds each match.
            var done: [PixelRect] = [], open: [PixelRect] = []
            rows: for row in 0...rows {
                var next: [PixelRect] = []
                var above = 0
                var column = 0
                while row < rows, column < columns {
                    guard changed[row * columns + column] else {
                        column += 1
                        continue
                    }
                    let start = column
                    while column < columns, changed[row * columns + column] { column += 1 }
                    // The runs above that start further left end here.
                    while above < open.count, open[above].x < start {
                        done.append(open[above])
                        above += 1
                    }
                    if above < open.count, open[above].x == start, open[above].width == column - start {
                        var rect = open[above]
                        rect.height += 1
                        next.append(rect)
                        above += 1
                    } else {
                        next.append(PixelRect(x: start, y: row, width: column - start, height: 1))
                    }
                }
                done += open[above...]
                open = next
                // A rectangle, once begun, is never taken back: past the most, these tiles are
                // too small, whatever the rows below hold.
                if done.count + open.count > FrameChange.maxTileRects { break rows }
            }
            if done.count + open.count <= FrameChange.maxTileRects {
                let rects = done.map {
                    PixelRect(
                        x: $0.x * side, y: $0.y * side, width: min($0.width * side, size.width - $0.x * side),
                        height: min($0.height * side, size.height - $0.y * side))
                }
                self = rects.isEmpty ? .nothing : .rects(FrameChange.combined([], rects))
                return
            }
            // Tiles twice as large, each changed where one of the four it holds is.
            let wider = (columns + 1) / 2, taller = (rows + 1) / 2
            var coarse = [Bool](repeating: false, count: wider * taller)
            for row in 0..<rows {
                for column in 0..<columns where changed[row * columns + column] {
                    coarse[row / 2 * wider + column / 2] = true
                }
            }
            (changed, columns, rows, side) = (coarse, wider, taller, side * 2)
        }
    }

    /// This change followed by `later`, as one change.
    public func merged(with later: FrameChange) -> FrameChange {
        switch (self, later) {
        case (.everything, _), (_, .everything): return .everything
        case (.nothing, _): return later
        case (_, .nothing): return self
        case (.rects(let earlier), .rects(let added)): return .rects(FrameChange.combined(earlier, added))
        }
    }

    /// Whether the change may have altered any pixel of `region`.
    public func touches(_ region: PixelRect) -> Bool {
        switch self {
        case .nothing: return false
        case .rects(let rects): return rects.contains { $0.intersects(region) }
        case .everything: return true
        }
    }

    private static func combined(_ earlier: [PixelRect], _ added: [PixelRect]) -> [PixelRect] {
        var all = earlier
        for rect in added { insert(rect, into: &all) }
        while all.count > maxRects {
            // The pair whose bounds take in the fewest pixels that neither of the two held.
            var closest = (first: 0, second: 1, extra: Int.max)
            for first in all.indices {
                for second in all.indices where second > first {
                    let extra = bounds(all[first], all[second]).area - all[first].area - all[second].area
                    if extra < closest.extra { closest = (first, second, extra) }
                }
            }
            let joined = bounds(all[closest.first], all[closest.second])
            all.remove(at: closest.second)
            all.remove(at: closest.first)
            insert(joined, into: &all)
        }
        return all
    }

    /// Adds a rectangle unless one already there holds it, and drops those it holds.
    private static func insert(_ rect: PixelRect, into all: inout [PixelRect]) {
        guard !all.contains(where: { $0.contains(rect) }) else { return }
        all.removeAll { rect.contains($0) }
        all.append(rect)
    }

    private static func bounds(_ a: PixelRect, _ b: PixelRect) -> PixelRect {
        let left = min(a.x, b.x), top = min(a.y, b.y)
        let right = max(a.x + a.width, b.x + b.width), bottom = max(a.y + a.height, b.y + b.height)
        return PixelRect(x: left, y: top, width: right - left, height: bottom - top)
    }
}

private extension PixelRect {
    var area: Int { width * height }
}
