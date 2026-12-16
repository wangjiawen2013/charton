/// The shapes a point mark can draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointShape {
    #[default]
    Circle = 0,
    Square = 1,
    Triangle = 2,
    Star = 3,
    Diamond = 4,
    Pentagon = 5,
    Hexagon = 6,
    Octagon = 7,
}

impl PointShape {
    /// A small number that identifies the shape.
    pub const fn gpu_id(&self) -> u32 {
        *self as u32
    }

    /// The order shapes are assigned in when no list is given.
    pub(crate) const LEGEND_SHAPES: &'static [PointShape] = &[
        PointShape::Circle,
        PointShape::Square,
        PointShape::Triangle,
        PointShape::Star,
        PointShape::Diamond,
        PointShape::Pentagon,
        PointShape::Hexagon,
    ];
}

impl From<&str> for PointShape {
    /// Reads a shape name such as `"circle"` or `"square"`. Unknown names
    /// become a circle.
    fn from(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "circle" => PointShape::Circle,
            "square" => PointShape::Square,
            "triangle" => PointShape::Triangle,
            "star" => PointShape::Star,
            "diamond" => PointShape::Diamond,
            "pentagon" => PointShape::Pentagon,
            "hexagon" => PointShape::Hexagon,
            _ => PointShape::Circle,
        }
    }
}

impl From<String> for PointShape {
    fn from(s: String) -> Self {
        PointShape::from(s.as_str())
    }
}
