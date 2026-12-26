//! Changes to the configuration file: one value is replaced or added, and every other byte stays as
//! the user left it.

use ra_core::classes::text::{List, Object};
use ra_protocol::app_files::AppFile;
use ra_words::say;
use serde_json::Value;

use crate::bridge::Refused;
use crate::config::{Folder, json};

pub struct Sheet {
    text: String,
    pub root: Value,
}

impl Sheet {
    pub fn read(text: String) -> Result<Self, String> {
        let root = json(&text)?;
        match root.is_object() {
            true => Ok(Self { text, root }),
            false => Err(say!("file.is_no_object").shown()),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Puts `value` at the path: in place of the one there, or with an object around it for each
    /// name the file lacks.
    pub fn put(&mut self, path: &[&str], value: &Value) -> Result<(), String> {
        *self = Self::read(with(&self.text, path, Some(&value.to_string()))?)?;
        Ok(())
    }

    /// Takes the value at the path out, if there is one.
    pub fn remove(&mut self, path: &[&str]) -> Result<(), String> {
        let there = path
            .iter()
            .try_fold(&self.root, |part, name| part.get(name));
        if there.is_some() {
            *self = Self::read(with(&self.text, path, None)?)?;
        }
        Ok(())
    }

    /// Takes out what is at the path, where there is something.
    pub fn take(&mut self, path: &[&str]) -> Result<(), String> {
        *self = Self::read(without(&self.text, path)?)?;
        Ok(())
    }

    /// Adds a model at the end of the file's.
    pub fn add_model(&mut self, entry: &str) -> Result<(), String> {
        let object = Object::read(&self.text)?;
        let models = List::read(object.get("models").unwrap_or("[]"))?;
        let more = models.with(models.items().count(), Some(entry));
        let text = object.with("models", Some(&more));
        *self = Self::read(text)?;
        Ok(())
    }

    pub fn models(&self) -> &[Value] {
        self.root["models"].as_array().map_or(&[], Vec::as_slice)
    }
}

/// `text` with `value` at the path, or with nothing there.
fn with(text: &str, path: &[&str], value: Option<&str>) -> Result<String, String> {
    let object = Object::read(text)?;
    let (name, rest) = path.split_first().expect("a path names something");
    if rest.is_empty() {
        return Ok(object.with(name, value));
    }
    // A value that is no object where one has to be (`"voice": null`) gives way to one.
    let inner = object.get(name).filter(|inner| inner.starts_with('{'));
    let inner = with(inner.unwrap_or("{}"), rest, value)?;
    Ok(object.with(name, Some(&inner)))
}

fn without(text: &str, path: &[&str]) -> Result<String, String> {
    let [name, rest @ ..] = path else {
        return Ok(text.into());
    };
    let object = Object::read(text)?;
    let inner = object.get(name).filter(|inner| inner.starts_with('{'));
    Ok(match (rest.is_empty(), inner) {
        (true, _) => object.with(name, None),
        (false, Some(inner)) => object.with(name, Some(&without(inner, rest)?)),
        (false, None) => text.into(),
    })
}

impl Folder {
    /// Makes one change and writes the file back whole, so that nobody reads it half done.
    pub fn change<T>(
        &self,
        edit: impl FnOnce(&mut Sheet) -> Result<T, Refused>,
    ) -> Result<T, Refused> {
        let before = self.text().map_err(Refused::failed)?;
        let mut sheet = Sheet::read(before.clone()).map_err(Refused::failed)?;
        let done = edit(&mut sheet)?;
        // An editor may have saved the file meanwhile, and this change was made to what was there
        // before.
        if self.text().map_err(Refused::failed)? != before {
            return Err(Refused::failed(say!("file.changed_meanwhile")));
        }
        self.write(AppFile::Config, &sheet.text)?;
        Ok(done)
    }

    /// Writes one of the app's files in one step.
    pub fn write(&self, place: AppFile, text: &str) -> Result<(), Refused> {
        let file = self.at(place);
        let new = file.with_file_name(format!("{}.new", place.name()));
        let said = |error: std::io::Error| Refused::failed(format!("{}: {error}", file.display()));
        std::fs::create_dir_all(place.part().within(&self.0)).map_err(said)?;
        std::fs::write(&new, text).map_err(said)?;
        std::fs::rename(&new, &file).map_err(said)
    }
}
