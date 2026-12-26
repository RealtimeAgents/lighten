/// tools.cell(board, x, y)
/// The cell [col, row] of a board that holds the point x, y of the screenshot; null off the board.
/// cost: no question to env.
/// by: shipped
function cell(board, x, y) {
  const [left, top] = board.rect;
  const col = Math.floor((x - left) / board.cw);
  const row = Math.floor((y - top) / board.ch);
  if (col < 0 || row < 0 || col >= board.cols || row >= board.rows) return null;
  return [col, row];
}
