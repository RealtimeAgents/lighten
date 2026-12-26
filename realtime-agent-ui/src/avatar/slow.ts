// What moves on her for as long as it is there, which can be hours: her bubbles, which bob, and the
// ring that goes out from Live's mark and from an open microphone. A CSS animation of these makes a
// new picture sixty times a second, and the system's window server puts each of them on the screen
// (on an Intel Mac a quarter of a core for bubbles that bob by three points). So the page moves them itself,
// a few times a second, by steps that are too small to be seen.

/** Between two pictures of them. */
export const SLOW_MS = 120;

/** How far the bubbles are off their places, in points, `ms` after they came: they stay there until
 * all have flown out, then go up by three and back in 3.6 s. */
export const bobOf = (ms: number): number => (ms < 1000 ? 0 : -1.5 * (1 - Math.cos(((ms - 1000) / 3600) * 2 * Math.PI)));

/** How far the ring is out, from 0 to 1, again every 1.6 s: fast at first. */
export const ringOf = (ms: number): number => {
  const part = (ms % 1600) / 1600;
  return part * (2 - part);
};
