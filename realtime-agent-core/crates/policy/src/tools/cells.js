/// tools.cells(env, board, classes, tolerance)
/// What is in every cell of a board (from tools.board), in one call: {known, rows}, rows from the
/// top, one character a cell: rows[row][col] is the class of the cell [col, row]. classes names
/// each class by one character and gives its colours: {".": [[240, 240, 240], [225, 225, 225]],
/// "x": [200, 40, 40]}. A cell is of the class whose colours cover most of its middle half, if
/// they cover a third of it; "?" otherwise.
/// cost: about 0.25 ms for 250 cells (one env.pixel a cell takes 19 ms).
/// by: shipped
function cells(env, board, classes, tolerance) {
  return env.cells(board.rect, board.cols, board.rows, classes, tolerance);
}
