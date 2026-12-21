//! Units of measure: names, symbols, parsing and conversion.
//!
//! Every unit converts to the base unit of its dimension as `base = value * factor + offset`;
//! the offset is non-zero only for temperatures.

use std::fmt;
use std::str::FromStr;

/// What a unit measures. Only units of the same dimension convert into each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dimension {
    Length,
    Mass,
    Volume,
    Time,
    Temperature,
}

impl Dimension {
    /// Every dimension, in display order.
    pub const ALL: [Dimension; 5] = [Dimension::Length, Dimension::Mass, Dimension::Volume, Dimension::Time, Dimension::Temperature];

    pub fn name(self) -> &'static str {
        match self {
            Dimension::Length => "length",
            Dimension::Mass => "mass",
            Dimension::Volume => "volume",
            Dimension::Time => "time",
            Dimension::Temperature => "temperature",
        }
    }

    /// The unit every other unit of this dimension converts through.
    pub fn base_unit(self) -> Unit {
        match self {
            Dimension::Length => Unit::Meter,
            Dimension::Mass => Unit::Kilogram,
            Dimension::Volume => Unit::Liter,
            Dimension::Time => Unit::Second,
            Dimension::Temperature => Unit::Kelvin,
        }
    }
}

/// The measurement system a unit belongs to. Time units are shared by all systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum System {
    Metric,
    Imperial,
    Universal,
    Nautical,
}

impl System {
    /// Every system, in display order.
    pub const ALL: [System; 4] = [System::Metric, System::Imperial, System::Universal, System::Nautical];

    pub fn name(self) -> &'static str {
        match self {
            System::Metric => "metric",
            System::Imperial => "imperial",
            System::Universal => "universal",
            System::Nautical => "nautical",
        }
    }
}

/// A unit of measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    // Length
    Micrometer,
    Millimeter,
    Centimeter,
    Meter,
    Kilometer,
    Inch,
    Foot,
    Yard,
    Mile,
    NauticalMile,
    // Mass
    Milligram,
    Gram,
    Kilogram,
    Tonne,
    Ounce,
    Pound,
    Stone,
    // Volume
    Milliliter,
    Liter,
    CubicMeter,
    Teaspoon,
    Tablespoon,
    Cup,
    Pint,
    Gallon,
    // Time
    Microsecond,
    Millisecond,
    Second,
    Minute,
    Hour,
    Day,
    Week,
    // Temperature
    Celsius,
    Fahrenheit,
    Kelvin,
}

impl Unit {
    /// Every unit, grouped by dimension.
    pub const ALL: [Unit; 35] = [
        Unit::Micrometer,
        Unit::Millimeter,
        Unit::Centimeter,
        Unit::Meter,
        Unit::Kilometer,
        Unit::Inch,
        Unit::Foot,
        Unit::Yard,
        Unit::Mile,
        Unit::NauticalMile,
        Unit::Milligram,
        Unit::Gram,
        Unit::Kilogram,
        Unit::Tonne,
        Unit::Ounce,
        Unit::Pound,
        Unit::Stone,
        Unit::Milliliter,
        Unit::Liter,
        Unit::CubicMeter,
        Unit::Teaspoon,
        Unit::Tablespoon,
        Unit::Cup,
        Unit::Pint,
        Unit::Gallon,
        Unit::Microsecond,
        Unit::Millisecond,
        Unit::Second,
        Unit::Minute,
        Unit::Hour,
        Unit::Day,
        Unit::Week,
        Unit::Celsius,
        Unit::Fahrenheit,
        Unit::Kelvin,
    ];

    /// The usual symbol, as printed after a quantity.
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Micrometer => "µm",
            Unit::Millimeter => "mm",
            Unit::Centimeter => "cm",
            Unit::Meter => "m",
            Unit::Kilometer => "km",
            Unit::Inch => "in",
            Unit::Foot => "ft",
            Unit::Yard => "yd",
            Unit::Mile => "mi",
            Unit::NauticalMile => "nmi",
            Unit::Milligram => "mg",
            Unit::Gram => "g",
            Unit::Kilogram => "kg",
            Unit::Tonne => "t",
            Unit::Ounce => "oz",
            Unit::Pound => "lb",
            Unit::Stone => "st",
            Unit::Milliliter => "mL",
            Unit::Liter => "L",
            Unit::CubicMeter => "m³",
            Unit::Teaspoon => "tsp",
            Unit::Tablespoon => "tbsp",
            Unit::Cup => "cup",
            Unit::Pint => "pt",
            Unit::Gallon => "gal",
            Unit::Microsecond => "µs",
            Unit::Millisecond => "ms",
            Unit::Second => "s",
            Unit::Minute => "min",
            Unit::Hour => "h",
            Unit::Day => "d",
            Unit::Week => "wk",
            Unit::Celsius => "°C",
            Unit::Fahrenheit => "°F",
            Unit::Kelvin => "K",
        }
    }

    /// The symbol in plain ASCII, for logs and file names.
    pub fn ascii_symbol(self) -> &'static str {
        match self {
            Unit::Micrometer => "um",
            Unit::Millimeter => "mm",
            Unit::Centimeter => "cm",
            Unit::Meter => "m",
            Unit::Kilometer => "km",
            Unit::Inch => "in",
            Unit::Foot => "ft",
            Unit::Yard => "yd",
            Unit::Mile => "mi",
            Unit::NauticalMile => "nmi",
            Unit::Milligram => "mg",
            Unit::Gram => "g",
            Unit::Kilogram => "kg",
            Unit::Tonne => "t",
            Unit::Ounce => "oz",
            Unit::Pound => "lb",
            Unit::Stone => "st",
            Unit::Milliliter => "mL",
            Unit::Liter => "L",
            Unit::CubicMeter => "m3",
            Unit::Teaspoon => "tsp",
            Unit::Tablespoon => "tbsp",
            Unit::Cup => "cup",
            Unit::Pint => "pt",
            Unit::Gallon => "gal",
            Unit::Microsecond => "us",
            Unit::Millisecond => "ms",
            Unit::Second => "s",
            Unit::Minute => "min",
            Unit::Hour => "h",
            Unit::Day => "d",
            Unit::Week => "wk",
            Unit::Celsius => "degC",
            Unit::Fahrenheit => "degF",
            Unit::Kelvin => "K",
        }
    }

    /// The symbol as LaTeX math, for the report generator.
    pub fn latex_symbol(self) -> &'static str {
        match self {
            Unit::Micrometer => r"\mu\mathrm{m}",
            Unit::Millimeter => r"\mathrm{mm}",
            Unit::Centimeter => r"\mathrm{cm}",
            Unit::Meter => r"\mathrm{m}",
            Unit::Kilometer => r"\mathrm{km}",
            Unit::Inch => r"\mathrm{in}",
            Unit::Foot => r"\mathrm{ft}",
            Unit::Yard => r"\mathrm{yd}",
            Unit::Mile => r"\mathrm{mi}",
            Unit::NauticalMile => r"\mathrm{nmi}",
            Unit::Milligram => r"\mathrm{mg}",
            Unit::Gram => r"\mathrm{g}",
            Unit::Kilogram => r"\mathrm{kg}",
            Unit::Tonne => r"\mathrm{t}",
            Unit::Ounce => r"\mathrm{oz}",
            Unit::Pound => r"\mathrm{lb}",
            Unit::Stone => r"\mathrm{st}",
            Unit::Milliliter => r"\mathrm{mL}",
            Unit::Liter => r"\mathrm{L}",
            Unit::CubicMeter => r"\mathrm{m}^3",
            Unit::Teaspoon => r"\mathrm{tsp}",
            Unit::Tablespoon => r"\mathrm{tbsp}",
            Unit::Cup => r"\mathrm{cup}",
            Unit::Pint => r"\mathrm{pt}",
            Unit::Gallon => r"\mathrm{gal}",
            Unit::Microsecond => r"\mu\mathrm{s}",
            Unit::Millisecond => r"\mathrm{ms}",
            Unit::Second => r"\mathrm{s}",
            Unit::Minute => r"\mathrm{min}",
            Unit::Hour => r"\mathrm{h}",
            Unit::Day => r"\mathrm{d}",
            Unit::Week => r"\mathrm{wk}",
            Unit::Celsius => r"{}^\circ\mathrm{C}",
            Unit::Fahrenheit => r"{}^\circ\mathrm{F}",
            Unit::Kelvin => r"\mathrm{K}",
        }
    }

    /// The singular English name.
    pub fn name(self) -> &'static str {
        match self {
            Unit::Micrometer => "micrometer",
            Unit::Millimeter => "millimeter",
            Unit::Centimeter => "centimeter",
            Unit::Meter => "meter",
            Unit::Kilometer => "kilometer",
            Unit::Inch => "inch",
            Unit::Foot => "foot",
            Unit::Yard => "yard",
            Unit::Mile => "mile",
            Unit::NauticalMile => "nautical mile",
            Unit::Milligram => "milligram",
            Unit::Gram => "gram",
            Unit::Kilogram => "kilogram",
            Unit::Tonne => "tonne",
            Unit::Ounce => "ounce",
            Unit::Pound => "pound",
            Unit::Stone => "stone",
            Unit::Milliliter => "milliliter",
            Unit::Liter => "liter",
            Unit::CubicMeter => "cubic meter",
            Unit::Teaspoon => "teaspoon",
            Unit::Tablespoon => "tablespoon",
            Unit::Cup => "cup",
            Unit::Pint => "pint",
            Unit::Gallon => "gallon",
            Unit::Microsecond => "microsecond",
            Unit::Millisecond => "millisecond",
            Unit::Second => "second",
            Unit::Minute => "minute",
            Unit::Hour => "hour",
            Unit::Day => "day",
            Unit::Week => "week",
            Unit::Celsius => "degree Celsius",
            Unit::Fahrenheit => "degree Fahrenheit",
            Unit::Kelvin => "kelvin",
        }
    }

    /// The plural English name. Most units just add an "s".
    pub fn plural(self) -> String {
        match self {
            Unit::Inch => "inches".to_string(),
            Unit::Foot => "feet".to_string(),
            Unit::Stone => "stone".to_string(),
            Unit::Celsius => "degrees Celsius".to_string(),
            Unit::Fahrenheit => "degrees Fahrenheit".to_string(),
            _ => format!("{}s", self.name()),
        }
    }

    /// The dimension this unit measures.
    pub fn dimension(self) -> Dimension {
        match self {
            Unit::Micrometer => Dimension::Length,
            Unit::Millimeter => Dimension::Length,
            Unit::Centimeter => Dimension::Length,
            Unit::Meter => Dimension::Length,
            Unit::Kilometer => Dimension::Length,
            Unit::Inch => Dimension::Length,
            Unit::Foot => Dimension::Length,
            Unit::Yard => Dimension::Length,
            Unit::Mile => Dimension::Length,
            Unit::NauticalMile => Dimension::Length,
            Unit::Milligram => Dimension::Mass,
            Unit::Gram => Dimension::Mass,
            Unit::Kilogram => Dimension::Mass,
            Unit::Tonne => Dimension::Mass,
            Unit::Ounce => Dimension::Mass,
            Unit::Pound => Dimension::Mass,
            Unit::Stone => Dimension::Mass,
            Unit::Milliliter => Dimension::Volume,
            Unit::Liter => Dimension::Volume,
            Unit::CubicMeter => Dimension::Volume,
            Unit::Teaspoon => Dimension::Volume,
            Unit::Tablespoon => Dimension::Volume,
            Unit::Cup => Dimension::Volume,
            Unit::Pint => Dimension::Volume,
            Unit::Gallon => Dimension::Volume,
            Unit::Microsecond => Dimension::Time,
            Unit::Millisecond => Dimension::Time,
            Unit::Second => Dimension::Time,
            Unit::Minute => Dimension::Time,
            Unit::Hour => Dimension::Time,
            Unit::Day => Dimension::Time,
            Unit::Week => Dimension::Time,
            Unit::Celsius => Dimension::Temperature,
            Unit::Fahrenheit => Dimension::Temperature,
            Unit::Kelvin => Dimension::Temperature,
        }
    }

    /// The measurement system. Anything not listed here is metric.
    pub fn system(self) -> System {
        match self {
            Unit::Inch
            | Unit::Foot
            | Unit::Yard
            | Unit::Mile
            | Unit::Ounce
            | Unit::Pound
            | Unit::Stone
            | Unit::Teaspoon
            | Unit::Tablespoon
            | Unit::Cup
            | Unit::Pint
            | Unit::Gallon
            | Unit::Fahrenheit => System::Imperial,
            Unit::Microsecond
            | Unit::Millisecond
            | Unit::Second
            | Unit::Minute
            | Unit::Hour
            | Unit::Day
            | Unit::Week => System::Universal,
            Unit::NauticalMile => System::Nautical,
            _ => System::Metric,
        }
    }

    /// Multiply by this to get the base unit of the dimension (after adding nothing; see `offset`).
    pub fn factor(self) -> f64 {
        match self {
            Unit::Micrometer => 1e-6,
            Unit::Millimeter => 1e-3,
            Unit::Centimeter => 1e-2,
            Unit::Meter => 1.0,
            Unit::Kilometer => 1e3,
            Unit::Inch => 0.0254,
            Unit::Foot => 0.3048,
            Unit::Yard => 0.9144,
            Unit::Mile => 1609.344,
            Unit::NauticalMile => 1852.0,
            Unit::Milligram => 1e-6,
            Unit::Gram => 1e-3,
            Unit::Kilogram => 1.0,
            Unit::Tonne => 1e3,
            Unit::Ounce => 0.028349523125,
            Unit::Pound => 0.45359237,
            Unit::Stone => 6.35029318,
            Unit::Milliliter => 1e-3,
            Unit::Liter => 1.0,
            Unit::CubicMeter => 1e3,
            Unit::Teaspoon => 0.00492892159375,
            Unit::Tablespoon => 0.01478676478125,
            Unit::Cup => 0.2365882365,
            Unit::Pint => 0.473176473,
            Unit::Gallon => 3.785411784,
            Unit::Microsecond => 1e-6,
            Unit::Millisecond => 1e-3,
            Unit::Second => 1.0,
            Unit::Minute => 60.0,
            Unit::Hour => 3600.0,
            Unit::Day => 86400.0,
            Unit::Week => 604800.0,
            Unit::Celsius => 1.0,
            Unit::Fahrenheit => 0.5555555555555556,
            Unit::Kelvin => 1.0,
        }
    }

    /// Added after scaling to reach the base unit; only temperatures have one.
    pub fn offset(self) -> f64 {
        match self {
            Unit::Celsius => 273.15,
            Unit::Fahrenheit => 255.3722222222222,
            _ => 0.0,
        }
    }

    /// Decimal places used by `format_quantity`.
    pub fn precision(self) -> usize {
        match self {
            Unit::Micrometer => 0,
            Unit::Millimeter => 1,
            Unit::Centimeter => 1,
            Unit::Meter => 2,
            Unit::Kilometer => 3,
            Unit::Inch => 2,
            Unit::Foot => 2,
            Unit::Yard => 2,
            Unit::Mile => 3,
            Unit::NauticalMile => 3,
            Unit::Milligram => 0,
            Unit::Gram => 1,
            Unit::Kilogram => 2,
            Unit::Tonne => 3,
            Unit::Ounce => 1,
            Unit::Pound => 2,
            Unit::Stone => 2,
            Unit::Milliliter => 0,
            Unit::Liter => 2,
            Unit::CubicMeter => 3,
            Unit::Teaspoon => 1,
            Unit::Tablespoon => 1,
            Unit::Cup => 2,
            Unit::Pint => 2,
            Unit::Gallon => 2,
            Unit::Microsecond => 0,
            Unit::Millisecond => 0,
            Unit::Second => 2,
            Unit::Minute => 2,
            Unit::Hour => 2,
            Unit::Day => 2,
            Unit::Week => 2,
            Unit::Celsius => 1,
            Unit::Fahrenheit => 1,
            Unit::Kelvin => 2,
        }
    }

    /// Whether this is the SI base (or coherent derived) unit of its dimension.
    pub fn is_si(self) -> bool {
        match self {
            Unit::Micrometer => false,
            Unit::Millimeter => false,
            Unit::Centimeter => false,
            Unit::Meter => true,
            Unit::Kilometer => false,
            Unit::Inch => false,
            Unit::Foot => false,
            Unit::Yard => false,
            Unit::Mile => false,
            Unit::NauticalMile => false,
            Unit::Milligram => false,
            Unit::Gram => false,
            Unit::Kilogram => true,
            Unit::Tonne => false,
            Unit::Ounce => false,
            Unit::Pound => false,
            Unit::Stone => false,
            Unit::Milliliter => false,
            Unit::Liter => false,
            Unit::CubicMeter => true,
            Unit::Teaspoon => false,
            Unit::Tablespoon => false,
            Unit::Cup => false,
            Unit::Pint => false,
            Unit::Gallon => false,
            Unit::Microsecond => false,
            Unit::Millisecond => false,
            Unit::Second => true,
            Unit::Minute => false,
            Unit::Hour => false,
            Unit::Day => false,
            Unit::Week => false,
            Unit::Celsius => false,
            Unit::Fahrenheit => false,
            Unit::Kelvin => true,
        }
    }

    /// Converts a value in this unit to the base unit of its dimension.
    pub fn to_base(self, value: f64) -> f64 {
        value * self.factor() + self.offset()
    }

    /// Converts a value in the base unit of this unit's dimension to this unit.
    pub fn from_base(self, value: f64) -> f64 {
        (value - self.offset()) / self.factor()
    }

    /// Every unit of one dimension, in `ALL` order.
    pub fn of_dimension(dim: Dimension) -> Vec<Unit> {
        Unit::ALL.iter().copied().filter(|u| u.dimension() == dim).collect()
    }

    /// Every unit of one system, in `ALL` order.
    pub fn of_system(system: System) -> Vec<Unit> {
        Unit::ALL.iter().copied().filter(|u| u.system() == system).collect()
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.symbol())
    }
}

/// Why a unit string or a conversion was rejected.
#[derive(Debug, Clone, PartialEq)]
pub enum UnitError {
    Unknown(String),
    Incompatible(Unit, Unit),
}

impl fmt::Display for UnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnitError::Unknown(s) => write!(f, "unknown unit {s:?}"),
            UnitError::Incompatible(a, b) => write!(f, "cannot convert {} to {}", a.name(), b.name()),
        }
    }
}

impl std::error::Error for UnitError {}

impl FromStr for Unit {
    type Err = UnitError;

    /// Accepts the symbol, the ASCII symbol, the name or the plural, ignoring case and surrounding space.
    fn from_str(s: &str) -> Result<Unit, UnitError> {
        match s.trim().to_lowercase().as_str() {
            "µm" | "um" | "micrometer" | "micrometers" => Ok(Unit::Micrometer),
            "mm" | "millimeter" | "millimeters" => Ok(Unit::Millimeter),
            "cm" | "centimeter" | "centimeters" => Ok(Unit::Centimeter),
            "m" | "meter" | "meters" => Ok(Unit::Meter),
            "km" | "kilometer" | "kilometers" => Ok(Unit::Kilometer),
            "in" | "inch" | "inches" => Ok(Unit::Inch),
            "ft" | "foot" | "feet" => Ok(Unit::Foot),
            "yd" | "yard" | "yards" => Ok(Unit::Yard),
            "mi" | "mile" | "miles" => Ok(Unit::Mile),
            "nmi" | "nautical mile" | "nautical miles" => Ok(Unit::NauticalMile),
            "mg" | "milligram" | "milligrams" => Ok(Unit::Milligram),
            "g" | "gram" | "grams" => Ok(Unit::Gram),
            "kg" | "kilogram" | "kilograms" => Ok(Unit::Kilogram),
            "t" | "tonne" | "tonnes" => Ok(Unit::Tonne),
            "oz" | "ounce" | "ounces" => Ok(Unit::Ounce),
            "lb" | "pound" | "pounds" => Ok(Unit::Pound),
            "st" | "stone" => Ok(Unit::Stone),
            "ml" | "milliliter" | "milliliters" => Ok(Unit::Milliliter),
            "l" | "liter" | "liters" => Ok(Unit::Liter),
            "m³" | "m3" | "cubic meter" | "cubic meters" => Ok(Unit::CubicMeter),
            "tsp" | "teaspoon" | "teaspoons" => Ok(Unit::Teaspoon),
            "tbsp" | "tablespoon" | "tablespoons" => Ok(Unit::Tablespoon),
            "cup" | "cups" => Ok(Unit::Cup),
            "pt" | "pint" | "pints" => Ok(Unit::Pint),
            "gal" | "gallon" | "gallons" => Ok(Unit::Gallon),
            "µs" | "us" | "microsecond" | "microseconds" => Ok(Unit::Microsecond),
            "ms" | "millisecond" | "milliseconds" => Ok(Unit::Millisecond),
            "s" | "second" | "seconds" => Ok(Unit::Second),
            "min" | "minute" | "minutes" => Ok(Unit::Minute),
            "h" | "hour" | "hours" => Ok(Unit::Hour),
            "d" | "day" | "days" => Ok(Unit::Day),
            "wk" | "week" | "weeks" => Ok(Unit::Week),
            "°c" | "degc" | "degree celsius" | "degrees celsius" => Ok(Unit::Celsius),
            "°f" | "degf" | "degree fahrenheit" | "degrees fahrenheit" => Ok(Unit::Fahrenheit),
            "k" | "kelvin" | "kelvins" => Ok(Unit::Kelvin),
            _ => Err(UnitError::Unknown(s.to_string())),
        }
    }
}

/// Converts `value` from one unit to another of the same dimension.
pub fn convert(value: f64, from: Unit, to: Unit) -> Result<f64, UnitError> {
    if from.dimension() != to.dimension() {
        return Err(UnitError::Incompatible(from, to));
    }
    Ok(to.from_base(from.to_base(value)))
}

/// Formats a quantity with the unit's precision and symbol, e.g. `"2.50 m"`.
pub fn format_quantity(value: f64, unit: Unit) -> String {
    format!("{:.*} {}", unit.precision(), value, unit.symbol())
}

/// Parses a quantity such as `"12.5 km"` or `"3ft"`.
pub fn parse_quantity(s: &str) -> Result<(f64, Unit), UnitError> {
    let s = s.trim();
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(s.len());
    let value = s[..split].parse::<f64>().map_err(|_| UnitError::Unknown(s.to_string()))?;
    Ok((value, s[split..].parse()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_unit_round_trips_through_its_symbols_and_names() {
        for u in Unit::ALL {
            for s in [u.symbol(), u.ascii_symbol(), u.name()] {
                assert_eq!(s.parse::<Unit>(), Ok(u), "{s}");
            }
            assert_eq!(u.plural().parse::<Unit>(), Ok(u), "{}", u.plural());
        }
    }

    #[test]
    fn every_dimension_has_exactly_one_si_unit() {
        for dim in Dimension::ALL {
            let si: Vec<Unit> = Unit::of_dimension(dim).into_iter().filter(|u| u.is_si()).collect();
            assert_eq!(si.len(), 1, "{}", dim.name());
        }
    }

    #[test]
    fn base_units_have_factor_one() {
        for dim in Dimension::ALL {
            assert_eq!(dim.base_unit().factor(), 1.0);
            assert_eq!(dim.base_unit().offset(), 0.0);
        }
    }
}
