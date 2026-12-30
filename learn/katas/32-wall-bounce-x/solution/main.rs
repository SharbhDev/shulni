pub fn reflect_wall_x(x: f32, vx: f32, half_w: f32) -> Option<(f32, f32)> {
    if !x.is_finite() || !vx.is_finite() || !half_w.is_finite() || half_w <= 0.0 {
        return None;
    }
    if x < -half_w {
        let nx = (-half_w + (-half_w - x)).clamp(-half_w, half_w);
        Some((nx, vx.abs()))
    } else if x > half_w {
        let nx = (half_w - (x - half_w)).clamp(-half_w, half_w);
        Some((nx, -vx.abs()))
    } else {
        Some((x, vx))
    }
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
