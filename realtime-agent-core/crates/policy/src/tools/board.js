/// tools.board(env, colors, tolerance, cols, rows, rect)
/// Finds a board of cells drawn in the colours `colors` ([[r, g, b], ...], within `tolerance`)
/// inside `rect` (the whole screenshot when left out): {found, rect: [x, y, w, h], cols, rows,
/// cw, ch}, cw and ch a cell's size in pixels. Give cols and rows when you counted them; left
/// out, they are measured on a board of two alternating colours, colors[0] and colors[1]. A board
/// that stays in its place is found once and kept in the state.
/// cost: about 4 ms for a whole 1366x768 frame.
/// by: shipped
function board(env, colors, tolerance, cols, rows, rect) {
  const frame = env.frame();
  const where = rect || [0, 0, frame.width, frame.height];
  let box = null;
  for (const rgb of colors) {
    const seen = env.color(where, rgb, tolerance);
    if (!seen.found) continue;
    const [x, y, w, h] = seen.rect;
    box = box === null
      ? [x, y, x + w, y + h]
      : [Math.min(box[0], x), Math.min(box[1], y), Math.max(box[2], x + w), Math.max(box[3], y + h)];
  }
  if (box === null) return { found: false };
  // The box around every pixel of the colours also takes in pixels of them elsewhere on the
  // screen (a picture on the same page): pare each side while a strip along it is mostly of
  // other colours, so that what is left is the board.
  const mostly = (r) => {
    let n = 0;
    for (const rgb of colors) n += env.color(r, rgb, tolerance).count;
    return n / Math.max(1, r[2] * r[3]) >= 0.35;
  };
  const S = 6;
  for (let pass = 0; pass < 2; pass++) {
    while (box[2] - box[0] > S && !mostly([box[0], box[1], S, box[3] - box[1]])) box[0] += S;
    while (box[2] - box[0] > S && !mostly([box[2] - S, box[1], S, box[3] - box[1]])) box[2] -= S;
    while (box[3] - box[1] > S && !mostly([box[0], box[1], box[2] - box[0], S])) box[1] += S;
    while (box[3] - box[1] > S && !mostly([box[0], box[3] - S, box[2] - box[0], S])) box[3] -= S;
  }
  const found = [box[0], box[1], box[2] - box[0], box[3] - box[1]];
  if (cols === undefined || rows === undefined) {
    if (colors.length < 2) return { found: false };
    const across = pitch(env, found, colors, tolerance, "x");
    const down = pitch(env, found, colors, tolerance, "y");
    if (across === null || down === null) return { found: false };
    cols = Math.round(found[2] / across);
    rows = Math.round(found[3] / down);
  }
  return { found: true, rect: found, cols, rows, cw: found[2] / cols, ch: found[3] / rows };
}

// The length of a cell along `axis` ("x" or "y") of a board of two alternating colours: of three
// lines across the board, the runs of one colour between two of the other are whole cells, and
// the median of their lengths is the length of one. Runs shorter than 3 pixels are the picture's
// noise, taken as part of the run before them. null when no whole cell is seen.
function pitch(env, [x, y, w, h], colors, tolerance, axis) {
  const near = (rgb, at, color) => Math.max(
    Math.abs(rgb[at] - color[0]), Math.abs(rgb[at + 1] - color[1]), Math.abs(rgb[at + 2] - color[2]));
  const whole = [];
  for (const share of [0.25, 0.5, 0.75]) {
    const line = axis === "x"
      ? [x, Math.floor(y + share * h), w, 1]
      : [Math.floor(x + share * w), y, 1, h];
    const rgb = env.pixels(line).rgb;
    const runs = [];
    for (let at = 0; at < rgb.length; at += 3) {
      const [a, b] = [near(rgb, at, colors[0]), near(rgb, at, colors[1])];
      const kind = Math.min(a, b) > tolerance ? -1 : a <= b ? 0 : 1;
      const last = runs[runs.length - 1];
      if (last !== undefined && last[0] === kind) last[1] += 1;
      else runs.push([kind, 1]);
    }
    const kept = [];
    for (const run of runs) {
      const last = kept[kept.length - 1];
      if (last !== undefined && (run[1] < 3 || last[0] === run[0])) last[1] += run[1];
      else kept.push(run);
    }
    for (let k = 1; k + 1 < kept.length; k++) {
      const kind = kept[k][0];
      if (kind >= 0 && kept[k - 1][0] === 1 - kind && kept[k + 1][0] === 1 - kind) whole.push(kept[k][1]);
    }
  }
  if (whole.length === 0) return null;
  whole.sort((a, b) => a - b);
  return whole[Math.floor(whole.length / 2)];
}
