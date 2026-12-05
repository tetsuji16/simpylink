//! Port positions of blocks in model coordinates (moved from the GUI for SLX, #176).
use crate::geom::{Point, Rect};
use crate::library::port_counts;
use crate::model::{Block, Orientation};

fn frac(port: u32, n: u32) -> Option<f64> {
    if n == 0 || port == 0 || port > n {
        None
    } else {
        Some((2 * port - 1) as f64 / (2 * n) as f64)
    }
}

/// Input port position for an orientation.
pub fn input_port_pos_o(r: Rect, port: u32, n: u32, o: Orientation) -> Point {
    let Some(f) = frac(port, n) else {
        return r.center();
    };
    match o {
        Orientation::Right => Point::new(r.left, r.top + r.height() * f),
        Orientation::Left => Point::new(r.right, r.top + r.height() * f),
        Orientation::Down => Point::new(r.right - r.width() * f, r.top),
        Orientation::Up => Point::new(r.left + r.width() * f, r.bottom),
    }
}

/// Output port position for an orientation.
pub fn output_port_pos_o(r: Rect, port: u32, n: u32, o: Orientation) -> Point {
    let Some(f) = frac(port, n) else {
        return r.center();
    };
    match o {
        Orientation::Right => Point::new(r.right, r.top + r.height() * f),
        Orientation::Left => Point::new(r.left, r.top + r.height() * f),
        Orientation::Down => Point::new(r.right - r.width() * f, r.bottom),
        Orientation::Up => Point::new(r.left + r.width() * f, r.top),
    }
}

/// Input port position (orientation Right).
pub fn input_port_pos(r: Rect, port: u32, n: u32) -> Point {
    input_port_pos_o(r, port, n, Orientation::Right)
}
/// Output port position (orientation Right).
pub fn output_port_pos(r: Rect, port: u32, n: u32) -> Point {
    output_port_pos_o(r, port, n, Orientation::Right)
}

/// Unit direction in which signals leave an output port.
pub fn out_dir(o: Orientation) -> (f64, f64) {
    match o {
        Orientation::Right => (1.0, 0.0),
        Orientation::Left => (-1.0, 0.0),
        Orientation::Down => (0.0, 1.0),
        Orientation::Up => (0.0, -1.0),
    }
}

/// All port positions of a block.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BlockPorts {
    /// Input port positions, by port number.
    pub inputs: Vec<Point>,
    /// Output port positions, by port number.
    pub outputs: Vec<Point>,
}

/// Port positions (empty if the block's port counts are invalid).
pub fn block_ports(block: &Block) -> BlockPorts {
    block_ports_at(block, block.position)
}

/// Port positions for the block drawn at `r`.
pub fn block_ports_at(block: &Block, r: Rect) -> BlockPorts {
    let Ok(c) = port_counts(block) else {
        return BlockPorts::default();
    };
    BlockPorts {
        inputs: (1..=c.inputs)
            .map(|p| input_port_pos_o(r, p, c.inputs, block.orientation))
            .collect(),
        outputs: (1..=c.outputs)
            .map(|p| output_port_pos_o(r, p, c.outputs, block.orientation))
            .collect(),
    }
}
