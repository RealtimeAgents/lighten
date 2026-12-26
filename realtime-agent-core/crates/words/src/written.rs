//! What every language writes in its own way, and no file has a text for: a number, an amount of money,
//! and several things of which one will do.

use fixed_decimal::Decimal;
use icu_decimal::DecimalFormatter;
use icu_decimal::options::{DecimalFormatterOptions, GroupingStrategy};
use icu_list::ListFormatter;
use icu_list::options::ListFormatterOptions;
use icu_locale::Locale;

use crate::{Wording, languages, say};

impl Wording {
    /// A number as each language writes it, with two digits after the point at the most: 1.5 is "1,5" in
    /// German.
    pub fn number(value: f64) -> Self {
        let mut value = to_a_hundredth(value);
        value.trim_end();
        Self::in_each(|tag| number(tag, &value))
    }

    /// An amount in US dollars, "$0.50"; in German "0,50 $".
    pub fn dollars(value: f64) -> Self {
        let value = to_a_hundredth(value);
        let amount = Self::in_each(|tag| number(tag, &value));
        say!("much.dollars", amount = amount)
    }

    /// "This, that or the other".
    pub fn one_of(these: &[Wording]) -> Self {
        Self::in_each(|tag| {
            let lists = locale(&say!("text.lists").in_language(tag));
            let list = ListFormatter::try_new_or(lists.into(), ListFormatterOptions::default());
            let these = these.iter().map(|one| one.in_language(tag));
            list.expect(BUILT_IN).format(these).to_string()
        })
    }

    fn in_each(written: impl Fn(&str) -> String) -> Self {
        let all = languages().map(|tag| (tag.to_string(), written(tag)));
        Self::each(all.collect())
    }
}

const BUILT_IN: &str = "the data is built in";

fn locale(tag: &str) -> Locale {
    tag.parse().expect("a file is named after its language")
}

fn number(tag: &str, value: &Decimal) -> String {
    let mut options = DecimalFormatterOptions::default();
    // A thousand stands as it is, "1000 rounds"; ten thousand is set apart.
    options.grouping_strategy = Some(GroupingStrategy::Min2);
    let numbers = DecimalFormatter::try_new(locale(tag).into(), options);
    numbers.expect(BUILT_IN).format(value).to_string()
}

/// With both digits, also where they are nought.
fn to_a_hundredth(value: f64) -> Decimal {
    let written = format!("{value:.2}");
    written.parse().expect("a number was written")
}
