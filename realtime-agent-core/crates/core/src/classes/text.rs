//! Changes fields of a JSON text and leaves every other byte of it as it was: the configuration
//! file is the user's, with an order and a layout of its own.

use std::ops::Range;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;

/// An object in its own words.
pub struct Object<'a> {
    text: &'a str,
    fields: Vec<Field>,
    /// Where the last field ends, or the opening brace.
    end: usize,
}

struct Field {
    name: String,
    /// The field with the space around it, without a comma.
    whole: Range<usize>,
    value: Range<usize>,
}

impl<'a> Object<'a> {
    pub fn read(text: &'a str) -> Result<Self, String> {
        let entries: Entries = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut end = text.find('{').expect("an object was read") + 1;
        let mut fields: Vec<Field> = Vec::new();
        for (name, value) in entries.0 {
            let from = value.get().as_ptr() as usize - text.as_ptr() as usize;
            let value = from..from + value.get().len();
            if let Some(before) = fields.last_mut() {
                before.whole.end += text[end..].find(',').expect("fields are parted");
                end = before.whole.end + 1;
            }
            fields.push(Field {
                name,
                whole: end..value.end,
                value: value.clone(),
            });
            end = value.end;
        }
        Ok(Self { text, fields, end })
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&'a str> {
        let field = self.fields.iter().find(|f| f.name == name)?;
        Some(&self.text[field.value.clone()])
    }

    /// The text with `value` for `name`: in its place, or after the last field. `None` takes the
    /// field out.
    pub fn with(&self, name: &str, value: Option<&str>) -> String {
        let text = self.text;
        let mut fields: Vec<String> = self
            .fields
            .iter()
            .filter_map(|f| match value {
                _ if f.name != name => Some(text[f.whole.clone()].to_owned()),
                Some(value) => Some(format!(
                    "{}{value}{}",
                    &text[f.whole.start..f.value.start],
                    &text[f.value.end..f.whole.end]
                )),
                None => None,
            })
            .collect();
        if let Some(value) = value
            && self.get(name).is_none()
        {
            // Laid out as the fields before it are. The first may stand right at the brace.
            let space = self.fields.last().map_or("", |last| {
                let whole = &text[last.whole.clone()];
                match &whole[..whole.len() - whole.trim_start().len()] {
                    "" if self.fields.len() == 1 => " ",
                    space => space,
                }
            });
            fields.push(format!("{space}{}: {value}", serde_json::json!(name)));
        }
        let start = text.find('{').expect("an object was read") + 1;
        format!(
            "{}{}{}",
            &text[..start],
            fields.join(","),
            &text[self.end..]
        )
    }
}

/// A list in its own words.
pub struct List<'a> {
    text: &'a str,
    /// Each item with the space around it, without a comma.
    whole: Vec<Range<usize>>,
}

impl<'a> List<'a> {
    pub fn read(text: &'a str) -> Result<Self, String> {
        let items: Vec<&'a RawValue> = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut from = text.find('[').expect("a list was read") + 1;
        let mut whole = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let mut end = item.get().as_ptr() as usize - text.as_ptr() as usize + item.get().len();
            if i + 1 < items.len() {
                end += text[end..].find(',').expect("items are parted");
            }
            whole.push(from..end);
            from = end + 1;
        }
        Ok(Self { text, whole })
    }

    pub fn items(&self) -> impl Iterator<Item = &'a str> {
        self.whole
            .iter()
            .map(|whole| self.text[whole.clone()].trim())
    }

    /// The text with `item` in the place of the one at `at`, or after the last. `None` takes the
    /// one there out.
    pub fn with(&self, at: usize, item: Option<&str>) -> String {
        let text = self.text;
        let mut items: Vec<&str> = self.whole.iter().map(|w| &text[w.clone()]).collect();
        // Laid out as the one it replaces, or as the last.
        let like = items.get(at).or(items.last()).copied().unwrap_or("");
        let space = &like[..like.len() - like.trim_start().len()];
        let new = item.map(|item| match items.get(at) {
            Some(old) => format!("{space}{item}{}", &old[old.trim_end().len()..]),
            None => format!("{space}{item}"),
        });
        items.splice(at..items.len().min(at + 1), new.as_deref());
        let start = text.find('[').expect("a list was read") + 1;
        let end = self.whole.last().map_or(start, |last| last.end);
        format!("{}{}{}", &text[..start], items.join(","), &text[end..])
    }
}

struct Entries<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Entries<'a> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Entries<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Entries(entries))
            }
        }
        from.deserialize_map(Fields)
    }
}
