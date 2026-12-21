use measure::{convert, format_quantity, parse_quantity, Dimension, System, Unit, UnitError};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9 * b.abs().max(1.0)
}

#[test]
fn length_conversions() {
    assert!(close(convert(1.0, Unit::Mile, Unit::Kilometer).unwrap(), 1.609344));
    assert!(close(convert(12.0, Unit::Inch, Unit::Foot).unwrap(), 1.0));
    assert!(close(convert(2500.0, Unit::Micrometer, Unit::Millimeter).unwrap(), 2.5));
}

#[test]
fn temperature_conversions() {
    assert!(close(convert(100.0, Unit::Celsius, Unit::Fahrenheit).unwrap(), 212.0));
    assert!(close(convert(-40.0, Unit::Fahrenheit, Unit::Celsius).unwrap(), -40.0));
    assert!(close(convert(0.0, Unit::Kelvin, Unit::Celsius).unwrap(), -273.15));
}

#[test]
fn incompatible_dimensions() {
    assert_eq!(convert(1.0, Unit::Meter, Unit::Second), Err(UnitError::Incompatible(Unit::Meter, Unit::Second)));
}

#[test]
fn parsing() {
    assert_eq!("FT".parse::<Unit>(), Ok(Unit::Foot));
    assert_eq!(" feet ".parse::<Unit>(), Ok(Unit::Foot));
    assert_eq!("degc".parse::<Unit>(), Ok(Unit::Celsius));
    assert_eq!("m3".parse::<Unit>(), Ok(Unit::CubicMeter));
    assert!("furlong".parse::<Unit>().is_err());
    assert_eq!(parse_quantity("12.5 km"), Ok((12.5, Unit::Kilometer)));
    assert_eq!(parse_quantity("3ft"), Ok((3.0, Unit::Foot)));
}

#[test]
fn names_and_systems() {
    assert_eq!(Unit::Foot.plural(), "feet");
    assert_eq!(Unit::Yard.plural(), "yards");
    assert_eq!(Unit::Celsius.plural(), "degrees Celsius");
    assert_eq!(Unit::Pound.system(), System::Imperial);
    assert_eq!(Unit::Hour.system(), System::Universal);
    assert_eq!(Unit::Liter.system(), System::Metric);
    assert_eq!(Unit::Gallon.dimension(), Dimension::Volume);
    assert_eq!(Unit::Microsecond.ascii_symbol(), "us");
    assert_eq!(Unit::Microsecond.symbol(), "µs");
}

#[test]
fn formatting() {
    assert_eq!(format_quantity(2.5, Unit::Meter), "2.50 m");
    assert_eq!(format_quantity(1.23456, Unit::Kilometer), "1.235 km");
    assert_eq!(Unit::Celsius.to_string(), "°C");
}

#[test]
fn metric_and_imperial_lengths_keep_their_order() {
    let names: Vec<&str> = Unit::of_system(System::Imperial)
        .into_iter()
        .filter(|u| u.dimension() == Dimension::Length)
        .map(|u| u.symbol())
        .collect();
    assert_eq!(names, ["in", "ft", "yd", "mi"]);
}
