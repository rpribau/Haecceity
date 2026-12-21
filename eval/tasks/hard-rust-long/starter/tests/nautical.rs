use measure::{convert, format_quantity, parse_quantity, Dimension, System, Unit};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9 * b.abs().max(1.0)
}

#[test]
fn names_and_symbols() {
    let u = Unit::NauticalMile;
    assert_eq!(u.symbol(), "nmi");
    assert_eq!(u.ascii_symbol(), "nmi");
    assert_eq!(u.latex_symbol(), r"\mathrm{nmi}");
    assert_eq!(u.name(), "nautical mile");
    assert_eq!(u.plural(), "nautical miles");
    assert_eq!(u.to_string(), "nmi");
}

#[test]
fn it_is_a_length_in_its_own_system() {
    assert_eq!(Unit::NauticalMile.dimension(), Dimension::Length);
    assert_eq!(Unit::NauticalMile.system(), System::Nautical);
    assert_eq!(System::Nautical.name(), "nautical");
    assert!(System::ALL.contains(&System::Nautical));
    assert_eq!(Unit::of_system(System::Nautical), [Unit::NauticalMile]);
    assert!(!Unit::NauticalMile.is_si());
}

#[test]
fn it_is_listed_with_the_other_lengths_after_miles() {
    let lengths = Unit::of_dimension(Dimension::Length);
    let mile = lengths.iter().position(|u| *u == Unit::Mile).unwrap();
    assert_eq!(lengths.get(mile + 1), Some(&Unit::NauticalMile));
    assert_eq!(Unit::ALL.len(), 35);
}

#[test]
fn conversions() {
    assert!(close(convert(1.0, Unit::NauticalMile, Unit::Meter).unwrap(), 1852.0));
    assert!(close(convert(10.0, Unit::Kilometer, Unit::NauticalMile).unwrap(), 10_000.0 / 1852.0));
    assert!(close(convert(1.0, Unit::NauticalMile, Unit::Mile).unwrap(), 1852.0 / 1609.344));
}

#[test]
fn parsing() {
    for s in ["nmi", "NMI", "nautical mile", "Nautical Miles", " nmi "] {
        assert_eq!(s.parse::<Unit>(), Ok(Unit::NauticalMile), "{s}");
    }
    assert_eq!(parse_quantity("12 nmi"), Ok((12.0, Unit::NauticalMile)));
}

#[test]
fn formatting_matches_miles() {
    assert_eq!(Unit::NauticalMile.precision(), Unit::Mile.precision());
    assert_eq!(format_quantity(2.5, Unit::NauticalMile), "2.500 nmi");
}
