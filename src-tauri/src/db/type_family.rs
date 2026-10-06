//! The single classification of a declared SQL type into a coercion family.
//!
//! Row writing and grid filtering both need the same answer — "what kind of
//! value does this column hold?" — before they build a bound value. Keeping one
//! classifier here means a column cannot be a number for a write and text for a
//! filter, which is exactly the drift a second table of type names would allow.
//!
//! [`crate::db::write`] uses the family to parse a written value;
//! [`crate::db::connector`] uses it to validate the operator a filter asks for
//! and to read the filter value.

/// The kind of value a declared SQL type holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColumnFamily {
    Integer,
    Real,
    Date,
    Text,
}

/// Base type names that store a whole number, across the spellings both engines
/// accept (`INTEGER`, `bigint(20) unsigned`, `int8`).
const INTEGER_TYPES: &[&str] = &[
    "bigint",
    "bigserial",
    "int",
    "int1",
    "int2",
    "int3",
    "int4",
    "int8",
    "integer",
    "mediumint",
    "serial",
    "serial2",
    "serial4",
    "serial8",
    "smallint",
    "smallserial",
    "tinyint",
    // A YEAR is its own number (2024), not a date string: a date parse would
    // reject the column's own values, so it belongs in the integer family.
    "year",
];

/// Base type names that store a fraction.
const REAL_TYPES: &[&str] = &[
    "dec", "decimal", "double", "fixed", "float", "float4", "float8", "numeric", "real",
];

/// Base type names that store a date and/or a clock time.
const DATE_TYPES: &[&str] = &["date", "datetime", "timestamp", "timestamptz", "time"];

/// The family a declared type belongs to.
///
/// The base name is matched whole, never as a substring: `POINT` contains "int"
/// and a spatial column is not an integer. A type outside every list is text,
/// the safe reading — SQLite re-applies the column's own affinity to a bound
/// string, and MySQL/MariaDB in its default strict mode refuses a string that
/// does not fit the column instead of coercing it.
pub(crate) fn column_family(data_type: &str) -> ColumnFamily {
    let base = base_type_name(data_type);
    if INTEGER_TYPES.contains(&base.as_str()) {
        ColumnFamily::Integer
    } else if REAL_TYPES.contains(&base.as_str()) {
        ColumnFamily::Real
    } else if DATE_TYPES.contains(&base.as_str()) {
        ColumnFamily::Date
    } else {
        ColumnFamily::Text
    }
}

/// The type name without its modifier: `int(11) unsigned` is `int`, and
/// `double precision` is `double`.
fn base_type_name(data_type: &str) -> String {
    let lowered = data_type.trim().to_ascii_lowercase();
    let head = match lowered.find('(') {
        Some(index) => &lowered[..index],
        None => lowered.as_str(),
    };
    head.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_base_type_names_are_classified() {
        for name in [
            "INTEGER",
            "int(11) unsigned",
            "bigint",
            "smallint",
            "serial",
            "int8",
            "yeaR",
        ] {
            assert_eq!(column_family(name), ColumnFamily::Integer, "{name}");
        }
        for name in ["REAL", "double", "DECIMAL(10,2)", "numeric", "float8"] {
            assert_eq!(column_family(name), ColumnFamily::Real, "{name}");
        }
        for name in ["DATE", "datetime", "TIMESTAMP", "time", "timestamptz"] {
            assert_eq!(column_family(name), ColumnFamily::Date, "{name}");
        }
        for name in ["TEXT", "varchar(255)", "POINT", "", "unsigned big int"] {
            assert_eq!(column_family(name), ColumnFamily::Text, "{name}");
        }
    }
}
