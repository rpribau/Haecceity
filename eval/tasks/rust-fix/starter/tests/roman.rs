use roman::{from_roman, to_roman};

#[test]
fn to_roman_examples() {
    assert_eq!(to_roman(3), "III");
    assert_eq!(to_roman(4), "IV");
    assert_eq!(to_roman(944), "CMXLIV");
    assert_eq!(to_roman(1994), "MCMXCIV");
}

#[test]
fn from_roman_examples() {
    assert_eq!(from_roman("III"), Some(3));
    assert_eq!(from_roman("IX"), Some(9));
    assert_eq!(from_roman("MCMXCIV"), Some(1994));
    assert_eq!(from_roman("ABC"), None);
}

#[test]
fn round_trip() {
    for n in 1..=3999 {
        assert_eq!(from_roman(&to_roman(n)), Some(n), "n = {n}");
    }
}
