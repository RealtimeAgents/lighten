//! Lines a model writes in a form of its own, read as the commands they stand for
//! ([`ModelConfig::lines`](crate::ModelConfig::lines)).

use futures_util::StreamExt;
use regex_lite::Regex;

use crate::config::LineForm;
use crate::{Event, Reply};

/// The forms of one model, in the order they are looked for: each finds what the ones before it
/// left.
#[derive(Debug, Clone)]
pub(crate) struct Forms(Vec<(Regex, String)>);

impl Forms {
    /// `None` for no forms, and why one of them is no regular expression.
    pub(crate) fn of(forms: &[LineForm]) -> Result<Option<Self>, String> {
        let read = |form: &LineForm| match Regex::new(&form.written) {
            Ok(written) => Ok((written, form.read.clone())),
            Err(error) => Err(format!("`lines`: \"{}\": {error}", form.written)),
        };
        let forms: Vec<_> = forms.iter().map(read).collect::<Result<_, _>>()?;
        Ok((!forms.is_empty()).then_some(Self(forms)))
    }

    fn read(&self, line: &str) -> String {
        let forms = self.0.iter();
        forms.fold(line.to_string(), |line, (written, read)| {
            written.replace(&line, read.as_str()).into_owned()
        })
    }

    /// The reply with each of its lines read so. A line is held until it is whole.
    pub(crate) fn over(self, mut reply: Reply) -> Reply {
        Box::pin(async_stream::stream! {
            let mut held = String::new();
            while let Some(event) = reply.next().await {
                match event {
                    Ok(Event::Text { delta, at }) => {
                        held.push_str(&delta);
                        let mut whole = String::new();
                        while let Some(end) = held.find('\n') {
                            whole.push_str(&self.read(&held[..end]));
                            whole.push('\n');
                            held.drain(..=end);
                        }
                        if !whole.is_empty() {
                            yield Ok(Event::Text { delta: whole, at });
                        }
                    }
                    Ok(Event::End { at, stop, usage }) => {
                        if !held.is_empty() {
                            yield Ok(Event::Text { delta: self.read(&held), at });
                        }
                        yield Ok(Event::End { at, stop, usage });
                    }
                    other => yield other,
                }
            }
        })
    }
}
