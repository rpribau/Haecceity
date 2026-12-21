use geo::Point;
use route::{legs, longest_leg, total_km};

fn p(lat: f64, lon: f64) -> Point {
    Point::new(lat, lon).unwrap()
}

#[test]
fn empty_and_single_stop_routes_have_no_length() {
    assert_eq!(total_km(&[]), 0.0);
    assert_eq!(total_km(&[p(51.5, -0.12)]), 0.0);
    assert!(longest_leg(&[p(51.5, -0.12)]).is_none());
}

#[test]
fn london_paris_berlin() {
    let stops = [p(51.5074, -0.1278), p(48.8566, 2.3522), p(52.52, 13.405)];
    let ls = legs(&stops);
    assert_eq!(ls.len(), 2);
    assert!((ls[0].km - 343.6).abs() < 1.0, "London-Paris was {}", ls[0].km);
    assert!((ls[1].km - 878.0).abs() < 2.0, "Paris-Berlin was {}", ls[1].km);
    assert!((total_km(&stops) - 1221.6).abs() < 3.0);
    let longest = longest_leg(&stops).unwrap();
    assert_eq!((longest.from, longest.to), (1, 2));
}

#[test]
fn invalid_points_are_rejected() {
    assert!(Point::new(91.0, 0.0).is_none());
    assert!(Point::new(0.0, -181.0).is_none());
}
