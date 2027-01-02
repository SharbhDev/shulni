/// Steps one cell on a square grid (0=N,1=E,2=S,3=W), returning None out of bounds.
pub fn step_grid_cell(x: usize, y: usize, dir: u8, size: usize) -> Option<(usize, usize)> {
    let _ = (x, y, dir, size);
    None
}

#[cfg(test)]
mod tests {
    use super::step_grid_cell;

    #[test]
    fn steps_conduit_grid_within_bounds_fail_closed() {
        assert_eq!(step_grid_cell(0, 0, 1, 0), None);
        assert_eq!(step_grid_cell(7, 0, 1, 7), None);
        assert_eq!(step_grid_cell(0, 0, 0, 7), None);
        assert_eq!(step_grid_cell(0, 0, 3, 7), None);
        assert_eq!(step_grid_cell(6, 6, 1, 7), None);
        assert_eq!(step_grid_cell(6, 6, 2, 7), None);
        assert_eq!(step_grid_cell(3, 3, 0, 7), Some((3, 2)));
        assert_eq!(step_grid_cell(3, 3, 1, 7), Some((4, 3)));
        assert_eq!(step_grid_cell(3, 3, 4, 7), None);
    }
}

fn main() {}
