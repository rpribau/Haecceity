/// A WGS84 coordinate in decimal degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
}

impl Point {
    /// Returns `None` if the latitude or longitude is out of range.
    pub fn new(lat: f64, lon: f64) -> Option<Point> {
        if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) {
            Some(Point { lat, lon })
        } else {
            None
        }
    }
}
