//! Pictures of a display, by Desktop Duplication: the system hands over each new picture of the
//! whole display at its own pixels, without the pointer. Windows that ask to be left out
//! (`WDA_EXCLUDEFROMCAPTURE`, as this program's own do) are not in it.

use std::time::Duration;

use ra_protocol::Rect;
use ra_shell::change::Picture;
use ra_shell::frames::{Screen, Shot};
use ra_words::{Wording, say};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_ROTATE90,
    DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
    DXGI_ERROR_UNSUPPORTED, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter1,
    IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{Error, Interface};

use crate::displays;

pub struct Duplicate {
    place: Rect,
    turned: DXGI_MODE_ROTATION,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pictures: IDXGIOutputDuplication,
    /// Where the processor can read a picture.
    readable: Option<ID3D11Texture2D>,
    is_first: bool,
}

/// The display's own output of its graphics card.
fn output(display: u32) -> Result<(IDXGIAdapter1, IDXGIOutput1, Rect), Wording> {
    // SAFETY: each call hands over what it made; numbers past the last one give an error.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|error| said(&error))?;
        for adapter in (0..).map_while(|n| factory.EnumAdapters1(n).ok()) {
            for output in (0..).map_while(|n| adapter.EnumOutputs(n).ok()) {
                let about = output.GetDesc().map_err(|error| said(&error))?;
                if displays::number(&about.DeviceName) == Some(display) {
                    let output = output.cast().map_err(|error| said(&error))?;
                    return Ok((adapter, output, displays::rect(&about.DesktopCoordinates)));
                }
            }
        }
    }
    Err(say!("screen.not_connected", display = display))
}

fn said(error: &Error) -> Wording {
    match error.code() {
        DXGI_ERROR_NOT_CURRENTLY_AVAILABLE => say!("screen.too_many"),
        DXGI_ERROR_UNSUPPORTED => say!("screen.wrong_card"),
        DXGI_ERROR_ACCESS_LOST => say!("screen.locked"),
        _ => say!("screen.no_picture", why = error.message()),
    }
}

/// Opens a display, on the thread that will watch it.
pub fn open(display: u32) -> Result<Box<dyn Screen>, Wording> {
    let (adapter, output, place) = output(display)?;
    let (mut device, mut context) = (None, None);
    // SAFETY: it writes the two where they are, and they are used on this thread only.
    let pictures = unsafe {
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|error| said(&error))?;
        let device = device.as_ref().expect("it was made");
        output
            .DuplicateOutput(device)
            .map_err(|error| said(&error))?
    };
    // SAFETY: it only reads.
    let turned = unsafe { pictures.GetDesc() }.Rotation;
    Ok(Box::new(Duplicate {
        place,
        turned,
        device: device.expect("it was made"),
        context: context.expect("it was made"),
        pictures,
        readable: None,
        is_first: true,
    }))
}

impl Duplicate {
    fn copied(&mut self, resource: &IDXGIResource) -> windows::core::Result<Picture> {
        let texture: ID3D11Texture2D = resource.cast()?;
        let mut about = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: the copy has the size and format of what is copied, and is read between its
        // mapping and the end of it, a row at a time.
        unsafe {
            texture.GetDesc(&mut about);
            debug_assert_eq!(about.Format, DXGI_FORMAT_B8G8R8A8_UNORM);
            if self.readable.is_none() {
                about.Usage = D3D11_USAGE_STAGING;
                about.BindFlags = 0;
                about.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                about.MiscFlags = 0;
                about.MipLevels = 1;
                about.ArraySize = 1;
                self.device
                    .CreateTexture2D(&about, None, Some(&mut self.readable))?;
            }
            let readable = self.readable.as_ref().expect("it was made");
            self.context.CopyResource(readable, &texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(readable, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let (row, rows) = (about.Width as usize * 4, about.Height as usize);
            let mut picture = Vec::with_capacity(row * rows);
            for n in 0..rows {
                let from = map.pData.cast::<u8>().add(n * map.RowPitch as usize);
                picture.extend_from_slice(std::slice::from_raw_parts(from, row));
            }
            self.context.Unmap(readable, 0);
            Ok(upright(
                Picture {
                    size: [about.Width, about.Height],
                    bgrx: picture,
                },
                self.turned,
            ))
        }
    }
}

/// The display as it is shown now, by the way that needs nothing to be drawn anew. This program's
/// own windows are not in it either.
fn as_it_stands(place: &Rect) -> windows::core::Result<Picture> {
    let [x, y, w, h] = [place.x, place.y, place.w, place.h].map(|side| side as i32);
    let about = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // From the top down.
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = std::ptr::null_mut();
    // SAFETY: the bitmap has four bytes for each pixel, which are read before it is freed; what is
    // made or lent here is given back.
    unsafe {
        let screen = GetDC(None);
        let canvas = CreateCompatibleDC(Some(screen));
        let bitmap = CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut pixels, None, 0);
        let picture = bitmap.and_then(|bitmap| {
            let before = SelectObject(canvas, bitmap.into());
            let how = SRCCOPY | CAPTUREBLT;
            let drawn = BitBlt(canvas, 0, 0, w, h, Some(screen), x, y, how);
            let length = w as usize * h as usize * 4;
            let picture = drawn.map(|()| Picture {
                size: [w as u32, h as u32],
                bgrx: std::slice::from_raw_parts(pixels.cast::<u8>(), length).to_vec(),
            });
            SelectObject(canvas, before);
            let _ = DeleteObject(bitmap.into());
            picture
        });
        let _ = DeleteDC(canvas);
        ReleaseDC(None, screen);
        picture
    }
}

/// The picture as the person sees it: the system hands it over as the display itself is built,
/// which may stand on its side.
pub fn upright(picture: Picture, turned: DXGI_MODE_ROTATION) -> Picture {
    let [w, h] = picture.size.map(|side| side as usize);
    let on_side = [picture.size[1], picture.size[0]];
    let size = match turned {
        DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270 => on_side,
        DXGI_MODE_ROTATION_ROTATE180 => picture.size,
        _ => return picture,
    };
    let from = |x: usize, y: usize| match turned {
        DXGI_MODE_ROTATION_ROTATE90 => (y, h - 1 - x),
        DXGI_MODE_ROTATION_ROTATE270 => (w - 1 - y, x),
        _ => (w - 1 - x, h - 1 - y),
    };
    let mut bgrx = Vec::with_capacity(picture.bgrx.len());
    for y in 0..size[1] as usize {
        for x in 0..size[0] as usize {
            let (x, y) = from(x, y);
            let at = (y * w + x) * 4;
            bgrx.extend_from_slice(&picture.bgrx[at..at + 4]);
        }
    }
    Picture { size, bgrx }
}

impl Screen for Duplicate {
    fn place(&self) -> Rect {
        self.place
    }

    fn next(&mut self, wait: Duration) -> Result<Option<Shot>, Wording> {
        let mut about = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        let wait = wait.as_millis().min(u32::MAX.into()) as u32;
        // SAFETY: what was handed over is given back below, before the next one is asked for.
        let got = unsafe {
            self.pictures
                .AcquireNextFrame(wait, &mut about, &mut resource)
        };
        match got {
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            got => got.map_err(|error| said(&error))?,
        }
        // Without a time nothing was drawn: only the pointer moved. The first one comes without
        // when the display rests, and may be all black.
        let picture = match resource.filter(|_| about.LastPresentTime != 0) {
            Some(resource) => self.copied(&resource).map(Some),
            None if self.is_first => as_it_stands(&self.place).map(Some),
            None => Ok(None),
        };
        // SAFETY: one was acquired.
        let _ = unsafe { self.pictures.ReleaseFrame() };
        let picture = picture.map_err(|error| said(&error))?;
        self.is_first &= picture.is_none();
        Ok(picture.map(|picture| Shot {
            picture,
            age: since(about.LastPresentTime),
            skipped: about.AccumulatedFrames.saturating_sub(1),
        }))
    }
}

/// How long ago the system's counter stood at `at`; none for 0, which is no time.
fn since(at: i64) -> Duration {
    let (mut now, mut second) = (0, 0);
    // SAFETY: each writes one number, and neither fails on a system this runs on.
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut second);
    }
    match at {
        0 => Duration::ZERO,
        at => Duration::from_secs_f64((now - at).max(0) as f64 / second.max(1) as f64),
    }
}
