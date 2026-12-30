use crate::models::CountLine;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// Return -1/0/1 for the two sides of a line in percent coordinates.
pub fn line_side(line: CountLine, point: Point) -> i8 {
    let cross = (line.y2 - line.y1) * (point.x - line.x1)
        - (line.x2 - line.x1) * (point.y - line.y1);
    if cross.abs() < 1e-4 {
        0
    } else if cross < 0.0 {
        -1
    } else {
        1
    }
}

/// A crossing is emitted only after the point moves from one non-zero side to
/// the other. Touching the line alone is not enough to count a vehicle.
pub fn crossed_line(line: CountLine, previous: Point, current: Point) -> bool {
    let previous_side = line_side(line, previous);
    let current_side = line_side(line, current);
    previous_side != 0 && current_side != 0 && previous_side != current_side
}

#[cfg(test)]
mod tests {
    use super::{crossed_line, line_side, Point};
    use crate::models::CountLine;

    #[test]
    fn line_side_distinguishes_both_sides_and_line() {
        let line = CountLine::parse("50,0,50,100").unwrap();
        assert!(line_side(line, Point { x: 40.0, y: 50.0 }) < 0);
        assert_eq!(line_side(line, Point { x: 50.0, y: 50.0 }), 0);
        assert!(line_side(line, Point { x: 60.0, y: 50.0 }) > 0);
    }

    #[test]
    fn parallel_motion_does_not_cross_line() {
        let line = CountLine::parse("0,50,100,50").unwrap();
        assert!(!crossed_line(
            line,
            Point { x: 20.0, y: 20.0 },
            Point { x: 80.0, y: 20.0 }
        ));
    }

    #[test]
    fn side_change_crosses_but_touching_line_does_not_emit_yet() {
        let line = CountLine::parse("50,0,50,100").unwrap();
        assert!(!crossed_line(
            line,
            Point { x: 40.0, y: 50.0 },
            Point { x: 50.0, y: 50.0 }
        ));
        assert!(crossed_line(
            line,
            Point { x: 40.0, y: 50.0 },
            Point { x: 60.0, y: 50.0 }
        ));
    }
}
