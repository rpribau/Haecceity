//! Route length and leg summaries on top of `geo`.

use geo::distance::haversine_km;
use geo::Point;

/// One leg of a route, between two consecutive stops.
#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
    pub from: usize,
    pub to: usize,
    pub km: f64,
}

/// Splits a route into legs. A route with fewer than two stops has no legs.
pub fn legs(stops: &[Point]) -> Vec<Leg> {
    stops
        .windows(2)
        .enumerate()
        .map(|(i, w)| Leg { from: i, to: i + 1, km: haversine_km(w[0], w[1]) })
        .collect()
}

/// Total length of a route in kilometres.
pub fn total_km(stops: &[Point]) -> f64 {
    legs(stops).iter().map(|l| l.km).sum()
}

/// The longest leg, if any.
pub fn longest_leg(stops: &[Point]) -> Option<Leg> {
    legs(stops).into_iter().max_by(|a, b| a.km.total_cmp(&b.km))
}
