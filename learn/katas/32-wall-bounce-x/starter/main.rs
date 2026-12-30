pub fn reflect_wall_x(x: f32, vx: f32, half_w: f32) -> Option<(f32, f32)> {
    let _ = (x, vx, half_w);
    todo!("reflect x and vx across [-half_w, half_w], returning None on invalid input")
}

#[cfg(test)]
mod tests {
    use super::reflect_wall_x;

    #[test]
    fn reflects_shot_x_between_walls() {
        assert_eq!(reflect_wall_x(f32::NAN, 1.0, 4.0), None);
        assert_eq!(reflect_wall_x(0.0, 1.0, 0.0), None);
        assert_eq!(reflect_wall_x(1.0, 2.0, 4.0), Some((1.0, 2.0)));
        assert_eq!(reflect_wall_x(4.5, 2.0, 4.0), Some((3.5, -2.0)));
        assert_eq!(reflect_wall_x(-4.25, -3.0, 4.0), Some((-3.75, 3.0)));
    }
}
