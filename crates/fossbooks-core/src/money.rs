use crate::error::CoreError;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{Add, Neg, Sub};

/// Fixed-point currency amount in exact cents (1 USD = 100 cents).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Money(pub i64);

impl Money {
    pub const ZERO: Self = Self(0);

    pub const fn from_cents(cents: i64) -> Self {
        Self(cents)
    }

    pub const fn cents(self) -> i64 {
        self.0
    }

    /// Parses decimal dollar strings like "1234.56", "-42.5", "$1,234.56".
    pub fn from_str_dollars(input: &str) -> Result<Self, CoreError> {
        let s = input.trim().replace([',', '$'], "");
        if s.is_empty() {
            return Err(CoreError::InvalidMoney(input.to_string()));
        }
        let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
            (true, r)
        } else if let Some(r) = s.strip_prefix('+') {
            (false, r)
        } else {
            (false, s.as_str())
        };
        if rest.is_empty() {
            return Err(CoreError::InvalidMoney(input.to_string()));
        }
        let mut parts = rest.split('.');
        let whole_str = parts.next().unwrap_or("");
        let frac_str = parts.next();
        if parts.next().is_some() {
            return Err(CoreError::InvalidMoney(input.to_string()));
        }
        if whole_str.is_empty() && frac_str.unwrap_or("").is_empty() {
            return Err(CoreError::InvalidMoney(input.to_string()));
        }
        if !whole_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err(CoreError::InvalidMoney(input.to_string()));
        }
        let whole: i64 = if whole_str.is_empty() {
            0
        } else {
            whole_str
                .parse()
                .map_err(|_| CoreError::InvalidMoney(input.to_string()))?
        };
        let frac: i64 = match frac_str {
            None | Some("") => 0,
            Some(f) => {
                if !f.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(CoreError::InvalidMoney(input.to_string()));
                }
                let fb = f.as_bytes();
                match fb.len() {
                    1 => ((fb[0] - b'0') as i64) * 10,
                    2 => ((fb[0] - b'0') as i64) * 10 + ((fb[1] - b'0') as i64),
                    _ => {
                        // Round half-up on 3rd decimal digit
                        let mut val = ((fb[0] - b'0') as i64) * 10 + ((fb[1] - b'0') as i64);
                        if fb[2] >= b'5' {
                            val += 1;
                        }
                        val
                    }
                }
            }
        };
        let total = whole
            .checked_mul(100)
            .and_then(|w| w.checked_add(frac))
            .ok_or(CoreError::MoneyOverflow)?;
        Ok(Self(if neg { -total } else { total }))
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, CoreError> {
        self.0
            .checked_add(rhs.0)
            .map(Self)
            .ok_or(CoreError::MoneyOverflow)
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, CoreError> {
        self.0
            .checked_sub(rhs.0)
            .map(Self)
            .ok_or(CoreError::MoneyOverflow)
    }

    /// Multiplies unit price in cents by quantity in milli-units (1_000 = 1.000 unit), rounding half-up.
    pub fn mul_qty_millis(self, qty_millis: i64) -> Result<Self, CoreError> {
        let prod = (self.0 as i128)
            .checked_mul(qty_millis as i128)
            .ok_or(CoreError::MoneyOverflow)?;
        let rounded = if prod >= 0 {
            (prod + 500) / 1_000
        } else {
            (prod - 500) / 1_000
        };
        i64::try_from(rounded)
            .map(Self)
            .map_err(|_| CoreError::MoneyOverflow)
    }

    /// Formats as plain dollars without thousands separator for edit boxes ("1234.56").
    pub fn to_plain_string(self) -> String {
        let abs = self.0.unsigned_abs();
        let whole = abs / 100;
        let cents = abs % 100;
        if self.0 < 0 {
            format!("-{whole}.{cents:02}")
        } else {
            format!("{whole}.{cents:02}")
        }
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let abs = self.0.unsigned_abs();
        let whole = abs / 100;
        let cents = abs % 100;
        let w_str = whole.to_string();
        let mut with_commas = String::with_capacity(w_str.len() + w_str.len() / 3);
        for (i, ch) in w_str.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                with_commas.push(',');
            }
            with_commas.push(ch);
        }
        let formatted: String = with_commas.chars().rev().collect();
        if self.0 < 0 {
            write!(f, "-${formatted}.{cents:02}")
        } else {
            write!(f, "${formatted}.{cents:02}")
        }
    }
}

impl Add for Money {
    type Output = Self;
    fn add(self, rhs: Self) -> Self::Output {
        Self(self.0.saturating_add(rhs.0))
    }
}

impl Sub for Money {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self::Output {
        Self(self.0.saturating_sub(rhs.0))
    }
}

impl Neg for Money {
    type Output = Self;
    fn neg(self) -> Self::Output {
        Self(self.0.saturating_neg())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_parse_and_format() {
        assert_eq!(Money::from_str_dollars("$1,234.56").unwrap(), Money(123_456));
        assert_eq!(Money::from_str_dollars("-42.5").unwrap(), Money(-4_250));
        assert_eq!(Money::from_str_dollars("12.345").unwrap(), Money(1_235));
        assert_eq!(Money(123_456).to_string(), "$1,234.56");
        assert_eq!(Money(-4_250).to_string(), "-$42.50");
        // Reject malformed/non-ASCII inputs cleanly without panicking
        for bad in ["10.€", "10.1é", "--5", "12.-5", "12.+5", "12.345abc", ".", "-", "+"] {
            assert!(Money::from_str_dollars(bad).is_err(), "expected Err for {bad:?}");
        }
    }

    #[test]
    fn qty_mul_rounds_half_up() {
        let unit = Money(1_995); // $19.95
        assert_eq!(unit.mul_qty_millis(2_500).unwrap(), Money(4_988)); // 49.875 -> 49.88
    }
}
