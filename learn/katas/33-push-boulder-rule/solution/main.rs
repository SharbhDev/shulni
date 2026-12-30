pub fn can_push_boulder(
    cols: usize,
    rows: usize,
    grid: &[u8],
    mx: usize,
    my: usize,
    dx: isize,
) -> Option<(usize, usize)> {
    if (dx != -1 && dx != 1)
        || cols == 0
        || rows == 0
        || cols.checked_mul(rows) != Some(grid.len())
        || mx >= cols
        || my >= rows
    {
        return None;
    }
    let bx = (mx as isize).checked_add(dx)?;
    let tx = bx.checked_add(dx)?;
    if bx < 0 || tx < 0 || bx >= cols as isize || tx >= cols as isize {
        return None;
    }
    let (bx, tx) = (bx as usize, tx as usize);
    if grid[my * cols + bx] == 3 && grid[my * cols + tx] == 0 {
        Some((tx, my))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::can_push_boulder;

    #[test]
    fn validates_horizontal_boulder_push() {
        // 0=Empty, 1=Dirt, 2=Wall, 3=Boulder
        let row = [
            2, 2, 2, 2, 2, 2,
            2, 0, 0, 3, 0, 2,
            2, 2, 2, 2, 2, 2,
        ];
        assert_eq!(can_push_boulder(6, 3, &row, 2, 1, 1), Some((4, 1)));
        assert_eq!(can_push_boulder(6, 3, &row, 4, 1, -1), Some((2, 1)));
        assert_eq!(can_push_boulder(6, 3, &row, 2, 1, 0), None);
        let blocked = [
            2, 2, 2, 2, 2, 2,
            2, 0, 0, 3, 1, 2,
            2, 2, 2, 2, 2, 2,
        ];
        assert_eq!(can_push_boulder(6, 3, &blocked, 2, 1, 1), None);
        assert_eq!(can_push_boulder(0, 3, &row, 2, 1, 1), None);
    }
}
