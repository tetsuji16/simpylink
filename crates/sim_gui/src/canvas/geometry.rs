//! Port positions and shapes (egui independent).
use sim_core::geom::{Point, Rect};
use sim_core::model::{Orientation, System};

/// Pointer distance, in screen pixels, within which a port is hit.
pub const PORT_HIT_RADIUS_PX: f32 = 8.0;
/// Pointer distance, in screen pixels, within which a line is hit.
pub const LINE_HIT_DISTANCE_PX: f32 = 5.0;
/// Width of an unconnected-port chevron in model units.
pub const CHEVRON_W: f64 = 6.0;
/// Height of an unconnected-port chevron in model units.
pub const CHEVRON_H: f64 = 8.0;

pub use sim_core::ports::{
    block_ports, block_ports_at, input_port_pos, input_port_pos_o, out_dir, output_port_pos,
    output_port_pos_o, BlockPorts,
};

fn chevron(tip: Point, dir: (f64, f64)) -> [Point; 3] {
    let (dx, dy) = dir;
    let (px, py) = (-dy, dx);
    let back = Point::new(tip.x - dx * CHEVRON_W, tip.y - dy * CHEVRON_W);
    [
        Point::new(back.x + px * CHEVRON_H / 2.0, back.y + py * CHEVRON_H / 2.0),
        Point::new(back.x - px * CHEVRON_H / 2.0, back.y - py * CHEVRON_H / 2.0),
        tip,
    ]
}

/// Input chevron for orientation Right: [(x-6,y-4),(x-6,y+4),(x,y)].
pub fn input_chevron(p: Point) -> [Point; 3] {
    let c = chevron(p, (1.0, 0.0));
    [
        Point::new(c[1].x, c[1].y.min(c[0].y)),
        Point::new(c[0].x, c[1].y.max(c[0].y)),
        c[2],
    ]
}
/// Output chevron for orientation Right: [(x,y-4),(x,y+4),(x+6,y)].
pub fn output_chevron(p: Point) -> [Point; 3] {
    [
        Point::new(p.x, p.y - 4.0),
        Point::new(p.x, p.y + 4.0),
        Point::new(p.x + 6.0, p.y),
    ]
}
/// Chevron for any orientation (pointing in the signal direction).
pub fn chevron_dir(port: Point, o: Orientation, is_input: bool) -> [Point; 3] {
    let d = out_dir(o);
    if is_input {
        chevron(port, d)
    } else {
        chevron(
            Point::new(port.x + d.0 * CHEVRON_W, port.y + d.1 * CHEVRON_W),
            d,
        )
    }
}

/// Union of all block rectangles.
pub fn system_bounds(sys: &System) -> Option<Rect> {
    sys.blocks
        .iter()
        .map(|b| b.position)
        .reduce(|a, b| a.union(&b))
}

/// Distance from `p` to segment ab and the projection parameter t.
pub fn distance_to_segment(p: Point, a: Point, b: Point) -> (f64, f64) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return (p.distance(a), 0.0);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    (p.distance(Point::new(a.x + t * dx, a.y + t * dy)), t)
}
