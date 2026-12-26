//! Pictures of a display: the root window's own, taken through shared memory whenever something
//! was drawn (XDamage). X11 has no window that stays out of a picture, so this app's own are taken
//! out of it here: where one is seen, the windows under it are put together again from what each
//! holds itself (XComposite).

use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use memmap2::MmapMut;
use ra_protocol::Rect;
use ra_shell::change::Picture;
use ra_shell::frames::{Screen, Shot};
use ra_shell::place::shared;
use ra_words::Wording;
use x11rb::connection::Connection;
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::damage::{ConnectionExt as _, ReportLevel};
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, ImageFormat};
use x11rb::protocol::{Event, shm};
use x11rb::rust_connection::RustConnection;

use super::desktop::{self, Seen};
use super::{connect, displays, draws, said, server};

/// Memory that the server writes a picture into.
struct Shared {
    segment: shm::Seg,
    memory: MmapMut,
}

pub struct Watched {
    connection: RustConnection,
    root: u32,
    display: u32,
    place: Rect,
    damage: u32,
    /// None for a server that shares no memory: one on another computer.
    shared: Option<Shared>,
    is_first: bool,
}

/// Pixels of four bytes each: blue, green, red and how much each covers, where that is said.
struct Part {
    at: Rect,
    pixels: Vec<u8>,
    /// The last byte says how much the pixel covers, and the colours are made fainter by it.
    is_clear: bool,
}

/// Opens a display, on the thread that will watch it.
pub fn open(display: u32) -> Result<Box<dyn Screen>, Wording> {
    let place =
        displays::rect_of(display).ok_or_else(|| format!("display {display} is not connected"))?;
    let (connection, screen) = connect()?;
    let about = &connection.setup().roots[screen];
    let (root, depth) = (about.root, about.root_depth);
    if depth != 24 {
        return Err(format!("the screen has {depth} bits a pixel; Lighten reads one of 24").into());
    }
    draws(&connection)?;
    let damage = connection.generate_id().map_err(said)?;
    connection
        .damage_create(damage, root, ReportLevel::NON_EMPTY)
        .map_err(said)?;
    let news = NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE;
    connection.randr_select_input(root, news).map_err(said)?;
    // Each window's picture is kept whole, also where another covers it; whoever draws the desktop
    // may ask for the same.
    connection
        .composite_redirect_subwindows(root, Redirect::AUTOMATIC)
        .map_err(said)?;
    let bytes = place.w as usize * place.h as usize * 4;
    let shared = share(&connection, bytes);
    Ok(Box::new(Watched {
        connection,
        root,
        display,
        place,
        damage,
        shared,
        is_first: true,
    }))
}

fn share(connection: &RustConnection, bytes: usize) -> Option<Shared> {
    let segment = connection.generate_id().ok()?;
    let made = connection
        .shm_create_segment(segment, bytes as u32, false)
        .ok()?;
    let made = made.reply().ok()?;
    // SAFETY: the memory is this program's and the server's alone, and is read only after the
    // server said that it is done writing.
    let memory = unsafe { MmapMut::map_mut(&made.shm_fd) }.ok()?;
    Some(Shared { segment, memory })
}

impl Watched {
    /// The part of `drawable` that has its corner at `x`, `y` in it, with its number of bits.
    fn grab(
        &self,
        drawable: u32,
        [x, y]: [i32; 2],
        [w, h]: [u32; 2],
    ) -> Result<(Vec<u8>, u8), String> {
        let (x, y, w, h) = (x as i16, y as i16, w as u16, h as u16);
        let format = ImageFormat::Z_PIXMAP;
        let bytes = usize::from(w) * usize::from(h) * 4;
        if let Some(shared) = self.shared.as_ref().filter(|it| it.memory.len() >= bytes) {
            let got = self.connection.shm_get_image(
                drawable,
                x,
                y,
                w,
                h,
                !0,
                format.into(),
                shared.segment,
                0,
            );
            let got = got.map_err(said)?.reply().map_err(said)?;
            return Ok((shared.memory[..bytes].to_vec(), got.depth));
        }
        let got = self.connection.get_image(format, drawable, x, y, w, h, !0);
        let got = got.map_err(said)?.reply().map_err(said)?;
        Ok((got.data, got.depth))
    }

    /// What a window shows of itself inside `area`.
    fn of_window(&self, one: &Seen, area: &Rect) -> Option<Part> {
        let geometry = self.connection.get_geometry(one.outer).ok()?.reply().ok()?;
        let whole = Rect {
            x: geometry.x.into(),
            y: geometry.y.into(),
            w: geometry.width.into(),
            h: geometry.height.into(),
        };
        let at = shared(&whole, area)?;
        let corner = [at.x - whole.x, at.y - whole.y].map(|side| side as i32);
        let border = i32::from(geometry.border_width);
        let corner = corner.map(|side| side - border);
        let size = [at.w, at.h].map(|side| side as u32);
        let (pixels, depth) = self.grab(one.outer, corner, size).ok()?;
        Some(Part {
            at,
            pixels,
            is_clear: depth == 32,
        })
    }

    /// The desktop's own picture inside `area`, where no window shows it.
    fn ground(&self, area: &Rect) -> Option<Part> {
        let x = server();
        let asked =
            x.connection
                .get_property(false, x.root, x.atoms._XROOTPMAP_ID, AtomEnum::PIXMAP, 0, 1);
        let pixmap = asked.ok()?.reply().ok()?.value32()?.next()?;
        let geometry = self.connection.get_geometry(pixmap).ok()?.reply().ok()?;
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: geometry.width.into(),
            h: geometry.height.into(),
        };
        let at = shared(&whole, area)?;
        let corner = [at.x, at.y].map(|side| side as i32);
        let size = [at.w, at.h].map(|side| side as u32);
        let (pixels, depth) = self.grab(pixmap, corner, size).ok()?;
        (depth == 24).then_some(Part {
            at,
            pixels,
            is_clear: false,
        })
    }

    /// Puts back what this app's own windows cover.
    fn without_own(&self, picture: &mut Picture) {
        let all = desktop::all();
        let own = desktop::own();
        let is_drawn_together = is_composited();
        let here = |one: &Seen| shared(&one.rect, &self.place).is_some();
        for (place, one) in all
            .iter()
            .enumerate()
            .filter(|(_, one)| one.pid == own && here(one))
        {
            let Some(mut cover) = self.of_window(one, &self.place) else {
                continue;
            };
            // Without a program that draws the windows together, what is clear is seen as black.
            cover.is_clear &= is_drawn_together;
            let Some(area) = cover.covers() else { continue };
            let size = [area.w, area.h].map(|side| side as u32);
            let mut under = Picture::new(size);
            let below = all[place + 1..].iter().rev().filter(|one| one.pid != own);
            let below = below.filter_map(|one| self.of_window(one, &area));
            for part in self.ground(&area).into_iter().chain(below) {
                part.onto(&mut under, [area.x, area.y]);
            }
            cover.replace(picture, [self.place.x, self.place.y], &under, &area);
        }
    }

    /// Waits for news of the display: whether something was drawn.
    fn wait(&self, wait: Duration) -> Result<bool, String> {
        let end = Instant::now() + wait;
        let mut drawn = false;
        loop {
            while let Some(event) = self.connection.poll_for_event().map_err(said)? {
                match event {
                    Event::DamageNotify(_) => drawn = true,
                    Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_)
                        if displays::rect_of(self.display) != Some(self.place) =>
                    {
                        return Err("the display changed".into());
                    }
                    _ => {}
                }
            }
            let left = end.saturating_duration_since(Instant::now());
            if drawn || left.is_zero() {
                return Ok(drawn);
            }
            poll(&self.connection, left);
        }
    }
}

/// Whether a program draws all windows together, so that clear ones show what is under them.
pub fn is_composited() -> bool {
    let x = server();
    let mut screens = x.connection.setup().roots.iter();
    let screen = screens.position(|one| one.root == x.root).unwrap_or(0);
    let name = format!("_NET_WM_CM_S{screen}");
    let atom = x.connection.intern_atom(false, name.as_bytes());
    let atom = atom
        .ok()
        .and_then(|asked| asked.reply().ok())
        .map(|got| got.atom);
    let owner = atom.and_then(|atom| x.connection.get_selection_owner(atom).ok()?.reply().ok());
    owner.is_some_and(|got| got.owner != x11rb::NONE)
}

impl Part {
    fn pixel(&self, x: usize, y: usize) -> &[u8] {
        let at = 4 * (y * self.at.w as usize + x);
        &self.pixels[at..at + 4]
    }

    /// The smallest rectangle with all that is seen of it.
    fn covers(&self) -> Option<Rect> {
        if !self.is_clear {
            return Some(self.at);
        }
        let (w, h) = (self.at.w as usize, self.at.h as usize);
        let seen = |row: &[u8]| row.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0);
        let rows: Vec<&[u8]> = self.pixels.chunks_exact(4 * w).collect();
        let top = rows.iter().position(|row| seen(row))?;
        let bottom = h - rows.iter().rev().position(|row| seen(row))?;
        let (mut left, mut right) = (w, 0);
        for row in &rows[top..bottom] {
            let pixels = row.as_chunks::<4>().0;
            if let Some(first) = pixels.iter().position(|pixel| pixel[3] != 0) {
                left = left.min(first);
                let last = pixels.iter().rposition(|pixel| pixel[3] != 0);
                right = right.max(last.map_or(0, |last| last + 1));
            }
        }
        Some(Rect {
            x: self.at.x + left as f64,
            y: self.at.y + top as f64,
            w: (right - left) as f64,
            h: (bottom - top) as f64,
        })
    }

    /// Lays it over what is in `picture`, whose corner is at `origin`.
    fn onto(&self, picture: &mut Picture, origin: [f64; 2]) {
        let [dx, dy] = [self.at.x - origin[0], self.at.y - origin[1]].map(|side| side as usize);
        let width = picture.size[0] as usize;
        for y in 0..self.at.h as usize {
            for x in 0..self.at.w as usize {
                let from = self.pixel(x, y);
                let at = 4 * ((y + dy) * width + x + dx);
                let into = &mut picture.bgrx[at..at + 4];
                let covers = if self.is_clear {
                    u32::from(from[3])
                } else {
                    255
                };
                for part in 0..3 {
                    let under = u32::from(into[part]) * (255 - covers) / 255;
                    into[part] = (u32::from(from[part]) + under).min(255) as u8;
                }
            }
        }
    }

    /// Puts `under`, which shows `area` of the screen, in the place of every pixel of `picture` that
    /// this one covers, be it a little.
    fn replace(&self, picture: &mut Picture, origin: [f64; 2], under: &Picture, area: &Rect) {
        let width = picture.size[0] as usize;
        let [dx, dy] = [area.x - origin[0], area.y - origin[1]].map(|side| side as usize);
        let [ox, oy] = [area.x - self.at.x, area.y - self.at.y].map(|side| side as usize);
        for y in 0..area.h as usize {
            for x in 0..area.w as usize {
                if self.is_clear && self.pixel(x + ox, y + oy)[3] == 0 {
                    continue;
                }
                let from = 4 * (y * under.size[0] as usize + x);
                let at = 4 * ((y + dy) * width + x + dx);
                picture.bgrx[at..at + 4].copy_from_slice(&under.bgrx[from..from + 4]);
            }
        }
    }
}

impl Screen for Watched {
    fn place(&self) -> Rect {
        self.place
    }

    fn next(&mut self, wait: Duration) -> Result<Option<Shot>, Wording> {
        if !self.wait(if self.is_first { Duration::ZERO } else { wait })? && !self.is_first {
            return Ok(None);
        }
        // What is drawn from now on is news again.
        let none = x11rb::NONE;
        let asked = self.connection.damage_subtract(self.damage, none, none);
        asked.map_err(said)?;
        let corner = [self.place.x, self.place.y].map(|side| side as i32);
        let size = [self.place.w, self.place.h].map(|side| side as u32);
        let begun = Instant::now();
        let (bgrx, _) = self.grab(self.root, corner, size)?;
        let mut picture = Picture { size, bgrx };
        self.without_own(&mut picture);
        self.is_first = false;
        Ok(Some(Shot {
            picture,
            age: begun.elapsed(),
            // The server says that something was drawn, not how often.
            skipped: 0,
        }))
    }
}

/// Waits until the server has written something, or for so long.
pub(super) fn poll(connection: &RustConnection, wait: Duration) {
    let mut about = libc::pollfd {
        fd: connection.stream().as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let wait = wait.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
    // SAFETY: it is one structure, and the descriptor is open for as long as the connection is.
    unsafe { libc::poll(&raw mut about, 1, wait) };
}
