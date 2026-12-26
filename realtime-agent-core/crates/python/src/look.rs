//! A way to look whose code is the file's ([`ra_core::look`]).

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use ra_core::cx::{BoxFuture, Cx, Refused};
use ra_core::look::{Asked, Look, Shown};
use serde::Deserialize;
use serde_json::json;

use crate::host::Host;
use crate::steps::Under;
use crate::wire::{Blob, Pictures, read};

/// As its file has it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct OfLook {
    object: u64,
    word: String,
    told: String,
    keeps: usize,
    seconds: f64,
}

pub(crate) struct Written {
    host: Arc<Host>,
    of: OfLook,
    within: Duration,
}

impl Written {
    pub fn new(host: Arc<Host>, of: OfLook) -> Result<Self, String> {
        let within = Duration::try_from_secs_f64(of.seconds)
            .map_err(|_| format!("the seconds of the look `{}` are no time", of.word))?;
        Ok(Self { host, of, within })
    }

    /// Its line, as the models are told of it.
    pub fn line(of: &OfLook) -> String {
        format!("  {}\n", of.told.trim())
    }
}

impl Look for Written {
    fn word(&self) -> &str {
        &self.of.word
    }

    fn told(&self) -> &str {
        &self.of.told
    }

    fn keeps(&self) -> usize {
        self.of.keeps
    }

    fn within(&self) -> Duration {
        self.within
    }

    fn look(self: Arc<Self>, cx: Cx, asked: Asked) -> BoxFuture<Result<Shown, Refused>> {
        Box::pin(async move {
            #[derive(Deserialize)]
            struct Told {
                text: String,
                pictures: Vec<Blob>,
            }
            let mut under = Under::new(&self.host, &cx);
            let params = json!({
                "object": self.of.object, "who": cx.who(), "with": asked.with,
                "image": asked.image, "written_in": asked.written_in,
                "at_s": asked.at.as_secs_f64(),
            });
            let shown = under.asks("look", params, Pictures::default()).await;
            let shown = shown.and_then(|(shown, pictures)| {
                under.is_to(|_| {
                    let Told {
                        text,
                        pictures: named,
                    } = read(shown)?;
                    let of = |blob: Blob| blob.of(&pictures);
                    let pictures = named
                        .into_iter()
                        .map(of)
                        .collect::<Result<Vec<Bytes>, _>>()?;
                    Ok(Shown { text, pictures })
                })
            });
            shown.map_err(|why| Refused(why.why()))
        })
    }
}
