//! How the small light by the pointer looks. The window it is in is the system's own
//! ([`crate::system::System::glow`]).

/// Across, in pixels of the pointer's own size.
pub const SIDE: i32 = 26;
/// From the pointer's tip to the light's middle: under the arrow, not on what it points at.
pub const FROM_TIP: [i32; 2] = [10, 14];
/// The blue of the big cursor's light (realtime-agent-ui/src/cursor).
const BLUE: [f64; 3] = [64.0, 140.0, 255.0];
/// How strong it is in the middle.
const STRONGEST: f64 = 0.55;

/// The light's pixels, blue, green, red and how much each covers, the colours made fainter by it.
pub fn light() -> Vec<u8> {
    let middle = f64::from(SIDE) / 2.0;
    let pixel = |at: i32| {
        let from = |side: i32| f64::from(side) + 0.5 - middle;
        let far = from(at % SIDE).hypot(from(at / SIDE)) / middle;
        let covers = (1.0 - far).clamp(0.0, 1.0).powi(2) * STRONGEST;
        let [r, g, b] = BLUE.map(|part| (part * covers).round() as u8);
        [b, g, r, (255.0 * covers).round() as u8]
    };
    (0..SIDE * SIDE).flat_map(pixel).collect()
}
