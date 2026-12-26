/// tools.find(env, board, rgb, tolerance, min_count)
/// Where the one thing of a colour is on a board: {found, cell: [col, row], x, y}, the cell that
/// holds the middle of its pixels; found with at least min_count of them (1 when left out). For
/// several things of one colour, env.blobs.
/// cost: about 0.1 ms.
/// by: shipped
function find(env, board, rgb, tolerance, min_count) {
  const seen = env.color(board.rect, rgb, tolerance);
  if (!seen.found || seen.count < (min_count || 1)) return { found: false };
  const x = Math.round(seen.x);
  const y = Math.round(seen.y);
  const cell = tools.cell(board, x, y);
  return cell === null ? { found: false } : { found: true, cell, x, y };
}
