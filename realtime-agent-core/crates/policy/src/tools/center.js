/// tools.center(board, cell)
/// The point [x, y] of the screenshot at the middle of the cell [col, row] of a board.
/// cost: no question to env.
/// by: shipped
function center(board, cell) {
  const [left, top] = board.rect;
  return [left + (cell[0] + 0.5) * board.cw, top + (cell[1] + 0.5) * board.ch];
}
