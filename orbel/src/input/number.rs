use std::cmp::Ordering;

use serde_json::{Number, Value};

use super::field::{Field, Measured, Schema, members};

impl Field for i32 {
    const EXPECTED: &'static str = "must be an integer";

    fn schema() -> Schema {
        members([("type", "integer".into()), ("format", "int32".into())])
    }

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_i64()?.try_into().ok()
    }
}

impl Measured for i32 {
    const UNIT: &'static str = "";
    const MINIMUM: &'static str = "minimum";
    const MAXIMUM: &'static str = "maximum";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        i64::from(*self).partial_cmp(&bound)
    }
}

impl Field for i64 {
    const EXPECTED: &'static str = "must be an integer";

    fn schema() -> Schema {
        members([("type", "integer".into()), ("format", "int64".into())])
    }

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_i64()
    }
}

impl Measured for i64 {
    const UNIT: &'static str = "";
    const MINIMUM: &'static str = "minimum";
    const MAXIMUM: &'static str = "maximum";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        self.partial_cmp(&bound)
    }
}

impl Field for u32 {
    const EXPECTED: &'static str = "must be a positive integer or zero";

    fn schema() -> Schema {
        members([("type", "integer".into()), ("format", "uint32".into()), ("minimum", 0.into())])
    }

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_u64()?.try_into().ok()
    }
}

impl Measured for u32 {
    const UNIT: &'static str = "";
    const MINIMUM: &'static str = "minimum";
    const MAXIMUM: &'static str = "maximum";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        i64::from(*self).partial_cmp(&bound)
    }
}

impl Field for u64 {
    const EXPECTED: &'static str = "must be a positive integer or zero";

    fn schema() -> Schema {
        members([("type", "integer".into()), ("format", "uint64".into()), ("minimum", 0.into())])
    }

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_u64()
    }
}

impl Measured for u64 {
    const UNIT: &'static str = "";
    const MINIMUM: &'static str = "minimum";
    const MAXIMUM: &'static str = "maximum";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        i128::from(*self).partial_cmp(&i128::from(bound))
    }
}

impl Field for f64 {
    const EXPECTED: &'static str = "must be a number";

    fn schema() -> Schema {
        members([("type", "number".into())])
    }

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok().filter(|number: &Self| number.is_finite())
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_f64()
    }
}

impl Measured for f64 {
    const UNIT: &'static str = "";
    const MINIMUM: &'static str = "minimum";
    const MAXIMUM: &'static str = "maximum";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        self.partial_cmp(&Number::from(bound).as_f64()?)
    }
}
