//! Reads the text in a picture, with the reader that Windows has built in, in the languages the
//! user has installed.

use ra_protocol::words::without_word_breaks;
use ra_protocol::{OcrLine, Rect};
use ra_shell::change::Picture;
use ra_shell::frames::scaled;
use ra_shell::place::Pixels;
use ra_shell::session::ReadText;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::System::UserProfile::GlobalizationPreferences;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::Result;

pub struct Windows;

/// A reader of one of the user's languages: there is none of several. One that has letters of its
/// own goes first, for its reader knows the Latin ones too, and an English one reads nothing else.
fn reader() -> Result<OcrEngine> {
    for name in GlobalizationPreferences::Languages()? {
        let language = Language::CreateLanguage(&name)?;
        if language.Script()? != "Latn" && OcrEngine::IsLanguageSupported(&language)? {
            return OcrEngine::TryCreateFromLanguage(&language);
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages()
}

/// A line's words as they are written. The reader takes each character of Chinese or Japanese for a
/// word of its own; Korean has spaces between its words.
pub fn joined(words: &[String]) -> String {
    let close = |c: Option<char>| {
        c.is_some_and(|c| {
            let sign = matches!(c, '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FFEF}');
            (sign || without_word_breaks(c)) && !matches!(c, '\u{AC00}'..='\u{D7A3}')
        })
    };
    let mut line = String::new();
    for word in words {
        if !(line.is_empty() || close(line.chars().next_back()) || close(word.chars().next())) {
            line.push(' ');
        }
        line.push_str(word);
    }
    line
}

/// The lines the reader finds, each in the picture's pixels.
fn found(reader: &OcrEngine, picture: &Picture) -> Result<Vec<OcrLine>> {
    let bytes = CryptographicBuffer::CreateFromByteArray(&picture.bgrx)?;
    let [w, h] = picture.size.map(|side| side as i32);
    let image = SoftwareBitmap::CreateCopyFromBuffer(&bytes, BitmapPixelFormat::Bgra8, w, h)?;
    let read = reader.RecognizeAsync(&image)?.join()?;
    let mut lines = Vec::new();
    for line in read.Lines()? {
        let mut around: Option<Rect> = None;
        let mut words = Vec::new();
        for word in line.Words()? {
            words.push(String::from_utf16_lossy(&word.Text()?));
            let r = word.BoundingRect()?;
            let [x, y, w, h] = [r.X, r.Y, r.Width, r.Height].map(f64::from);
            around = Some(match around {
                None => Rect { x, y, w, h },
                Some(a) => {
                    let (left, top) = (a.x.min(x), a.y.min(y));
                    Rect {
                        x: left,
                        y: top,
                        w: (a.x + a.w).max(x + w) - left,
                        h: (a.y + a.h).max(y + h) - top,
                    }
                }
            });
        }
        if let Some(rect) = around {
            lines.push(OcrLine {
                text: joined(&words),
                rect,
                // It says of no line how sure it is.
                confidence: 1.0,
            });
        }
    }
    Ok(lines)
}

/// The reader finds nothing in a picture with a side of fewer pixels than this, such as the place of
/// one line of small text.
const LEAST: u32 = 40;
/// Such a one is shown to it so many times larger, and with so many pixels of its edge around it.
const LARGER: u32 = 3;
const ROOM: u32 = 10;

/// The picture so many times side by side, with room around them.
fn laid(picture: &Picture, times: u32) -> Picture {
    let [w, h] = picture.size;
    let size = [w * times + 2 * ROOM, h + 2 * ROOM];
    let near = |at: u32, side: u32| at.saturating_sub(ROOM).min(side - 1);
    let pixels = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y)));
    let bgrx = pixels.flat_map(|(x, y)| {
        let at = 4 * (near(y, h) * w + near(x, w * times) % w) as usize;
        &picture.bgrx[at..at + 4]
    });
    Picture {
        size,
        bgrx: bgrx.copied().collect(),
    }
}

/// Where the picture is other than in its corner, with a little room; none when it is of one colour.
fn drawn(picture: &Picture) -> Option<Pixels> {
    /// Less of a difference is a shade.
    const SHADE: u8 = 48;
    let [w, h] = picture.size;
    let corner = &picture.bgrx[..3];
    let other = |x: u32, y: u32| {
        let at = 4 * (y * w + x) as usize;
        let here = picture.bgrx[at..at + 3].iter().zip(corner);
        here.into_iter().any(|(a, b)| a.abs_diff(*b) > SHADE)
    };
    let columns: Vec<u32> = (0..w).filter(|x| (0..h).any(|y| other(*x, y))).collect();
    let rows: Vec<u32> = (0..h).filter(|y| (0..w).any(|x| other(x, *y))).collect();
    let span = |all: &[u32], end: u32| {
        let from = all.first()?.saturating_sub(2);
        Some((from, (all.last()? + 3).min(end) - from))
    };
    let ((x, w), (y, h)) = (span(&columns, w)?, span(&rows, h)?);
    Some(Pixels { x, y, w, h })
}

/// The sides of a place that is looked at for one character.
const MOST: u32 = 400;

/// The one character that a place shows. The reader leaves out a character that stands alone, such as
/// the first points of a game, and reads three of the same in a row.
fn alone(reader: &OcrEngine, picture: &Picture) -> Result<Option<OcrLine>> {
    let small = picture.size.iter().all(|side| *side <= MOST);
    let place = small.then(|| drawn(picture)).flatten();
    let Some(place) = place.filter(|place| place.w <= place.h) else {
        return Ok(None);
    };
    let one = picture.part(&place);
    let larger = match place.h < LEAST {
        true => scaled(&one, one.size.map(|side| side * LARGER)),
        false => one,
    };
    let read = found(reader, &laid(&larger, 3))?;
    let read: Vec<char> = read.iter().flat_map(|line| line.text.chars()).collect();
    let read: Vec<char> = read.into_iter().filter(|c| !c.is_whitespace()).collect();
    let same = matches!(read[..], [a, b, c] if a == b && b == c);
    Ok(same.then(|| OcrLine {
        text: read[0].into(),
        rect: place.rect(),
        confidence: 1.0,
    }))
}

fn lines(picture: &Picture) -> Result<Vec<OcrLine>> {
    // SAFETY: a thread that has COM already keeps it as it is.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let reader = reader()?;
    let mut lines = match picture.size.iter().any(|side| *side < LEAST) {
        true => {
            let larger = scaled(picture, picture.size.map(|side| side * LARGER));
            let mut lines = found(&reader, &laid(&larger, 1))?;
            let [by, room] = [LARGER, ROOM].map(f64::from);
            for line in &mut lines {
                let Rect { x, y, w, h } = line.rect;
                line.rect = Rect {
                    x: (x - room) / by,
                    y: (y - room) / by,
                    w: w / by,
                    h: h / by,
                };
            }
            lines
        }
        false => found(&reader, picture)?,
    };
    if lines.is_empty() {
        lines.extend(alone(&reader, picture)?);
    }
    Ok(lines)
}

impl ReadText for Windows {
    fn read(&self, picture: &Picture) -> std::result::Result<Vec<OcrLine>, String> {
        lines(picture).map_err(|error| match error.message() {
            why if why.is_empty() => {
                "Windows has no text reader for the user's languages; one comes with a language in \
                 Windows' settings"
                    .into()
            }
            why => format!("Windows could not read the picture's text: {why}"),
        })
    }
}
