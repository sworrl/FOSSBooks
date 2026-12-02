use crate::error::CoreError;
use serde::{Deserialize, Serialize};

/// Six unit-of-measure families matching Enterprise 24 `Data\UOMConversions.dat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UomFamily {
    Count,
    Weight,
    Length,
    Volume,
    Area,
    Time,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UomUnit {
    pub id: String,
    pub abbreviation: String,
    pub family: UomFamily,
    /// Ratio relative to the family base unit in millionths (1_000_000 = 1.0 base unit).
    pub ratio_micros: i64,
}

pub fn builtin_units() -> Vec<UomUnit> {
    vec![
        UomUnit { id: "each".into(), abbreviation: "ea".into(), family: UomFamily::Count, ratio_micros: 1_000_000 },
        UomUnit { id: "pair".into(), abbreviation: "pr".into(), family: UomFamily::Count, ratio_micros: 2_000_000 },
        UomUnit { id: "dozen".into(), abbreviation: "dz".into(), family: UomFamily::Count, ratio_micros: 12_000_000 },
        UomUnit { id: "case".into(), abbreviation: "cs".into(), family: UomFamily::Count, ratio_micros: 24_000_000 },
        UomUnit { id: "pallet".into(), abbreviation: "plt".into(), family: UomFamily::Count, ratio_micros: 1_200_000_000 },
        UomUnit { id: "pound".into(), abbreviation: "lb".into(), family: UomFamily::Weight, ratio_micros: 1_000_000 },
        UomUnit { id: "ounce".into(), abbreviation: "oz".into(), family: UomFamily::Weight, ratio_micros: 62_500 },
        UomUnit { id: "ton".into(), abbreviation: "ton".into(), family: UomFamily::Weight, ratio_micros: 2_000_000_000 },
        UomUnit { id: "kilogram".into(), abbreviation: "kg".into(), family: UomFamily::Weight, ratio_micros: 2_204_623 },
        UomUnit { id: "foot".into(), abbreviation: "ft".into(), family: UomFamily::Length, ratio_micros: 1_000_000 },
        UomUnit { id: "inch".into(), abbreviation: "in".into(), family: UomFamily::Length, ratio_micros: 83_333 },
        UomUnit { id: "yard".into(), abbreviation: "yd".into(), family: UomFamily::Length, ratio_micros: 3_000_000 },
        UomUnit { id: "gallon".into(), abbreviation: "gal".into(), family: UomFamily::Volume, ratio_micros: 1_000_000 },
        UomUnit { id: "quart".into(), abbreviation: "qt".into(), family: UomFamily::Volume, ratio_micros: 250_000 },
        UomUnit { id: "fluid_ounce".into(), abbreviation: "floz".into(), family: UomFamily::Volume, ratio_micros: 7_812 },
        UomUnit { id: "square_foot".into(), abbreviation: "sqft".into(), family: UomFamily::Area, ratio_micros: 1_000_000 },
        UomUnit { id: "hour".into(), abbreviation: "hr".into(), family: UomFamily::Time, ratio_micros: 1_000_000 },
        UomUnit { id: "minute".into(), abbreviation: "min".into(), family: UomFamily::Time, ratio_micros: 16_667 },
    ]
}

pub fn find_unit(code: &str) -> Result<UomUnit, CoreError> {
    let key = code.trim().to_ascii_lowercase();
    builtin_units()
        .into_iter()
        .find(|u| u.id == key || u.abbreviation == key)
        .ok_or_else(|| CoreError::UnknownUom(code.to_string()))
}

/// Converts milli-quantities (1_000 = 1.0 unit) between two units in the same family.
pub fn convert_qty_millis(qty_millis: i64, from_code: &str, to_code: &str) -> Result<i64, CoreError> {
    let from = find_unit(from_code)?;
    let to = find_unit(to_code)?;
    if from.family != to.family {
        return Err(CoreError::IncompatibleUom {
            from: from.abbreviation,
            to: to.abbreviation,
        });
    }
    let num = (qty_millis as i128) * (from.ratio_micros as i128);
    let den = to.ratio_micros as i128;
    let res = if num >= 0 {
        (num + den / 2) / den
    } else {
        (num - den / 2) / den
    };
    i64::try_from(res).map_err(|_| CoreError::MoneyOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uom_conversions() {
        assert_eq!(convert_qty_millis(2_000, "dz", "ea").unwrap(), 24_000);
        assert_eq!(convert_qty_millis(32_000, "oz", "lb").unwrap(), 2_000);
        assert!(convert_qty_millis(1_000, "lb", "gal").is_err());
    }
}
