//! The X server: one connection for what is asked of it, on any thread. What waits for the
//! server's news has a connection of its own ([`capture`], [`person`]).

pub mod capture;
pub mod desktop;
pub mod displays;
pub mod input;
pub mod keyboard;
pub mod let_go;
pub mod person;

use std::sync::OnceLock;

use ra_words::{Wording, say};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::Window as Id;
use x11rb::protocol::{composite, damage, randr, shape, shm, xfixes, xinput, xtest};
use x11rb::rust_connection::RustConnection;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        UTF8_STRING,
        WM_STATE,
        _GTK_FRAME_EXTENTS,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CURRENT_DESKTOP,
        _NET_FRAME_EXTENTS,
        _NET_WM_NAME,
        _NET_WM_OPAQUE_REGION,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_MODAL,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_WINDOW_OPACITY,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WORKAREA,
        _NET_CLOSE_WINDOW,
        _XROOTPMAP_ID,
    }
}

pub struct Server {
    pub connection: RustConnection,
    pub root: Id,
    pub atoms: Atoms,
}

static SERVER: OnceLock<Server> = OnceLock::new();

/// Connects, once; or says why there is no screen to work on.
pub fn open() -> Result<&'static Server, Wording> {
    if let Some(server) = SERVER.get() {
        return Ok(server);
    }
    let (connection, screen) = connection()?;
    let root = connection.setup().roots[screen].root;
    let lacks = |what: &str| format!("the X server has no {what}, which Lighten needs");
    for (name, extension) in [
        (
            xtest::X11_EXTENSION_NAME,
            "XTEST (it posts the mouse and the keyboard)",
        ),
        (
            xinput::X11_EXTENSION_NAME,
            "XInput 2 (it shows the user's own input)",
        ),
        (randr::X11_EXTENSION_NAME, "RandR (it lists the displays)"),
        (
            shape::X11_EXTENSION_NAME,
            "Shape (it says where a window takes clicks)",
        ),
    ] {
        let there = connection.extension_information(name).map_err(said)?;
        there.ok_or_else(|| lacks(extension))?;
    }
    // An Xwayland shows the X programs of a Wayland session, and of the person's input only what
    // goes to them.
    if connection
        .extension_information("XWAYLAND")
        .map_err(said)?
        .is_some()
    {
        return Err(say!("start.wayland"));
    }
    let atoms = Atoms::new(&connection)
        .map_err(said)?
        .reply()
        .map_err(said)?;
    use randr::ConnectionExt as _;
    use xinput::ConnectionExt as _;
    // Each extension has to be told which of its versions this program speaks.
    connection
        .randr_query_version(1, 5)
        .map_err(said)?
        .reply()
        .map_err(said)?;
    connection
        .xinput_xi_query_version(2, 2)
        .map_err(said)?
        .reply()
        .map_err(said)?;
    Ok(SERVER.get_or_init(|| Server {
        connection,
        root,
        atoms,
    }))
}

/// The server, once [`open`] has found it.
pub fn server() -> &'static Server {
    SERVER.get().expect("a program opens it first")
}

/// Another connection to it.
pub fn connect() -> Result<(RustConnection, usize), String> {
    Ok(connection()?)
}

fn connection() -> Result<(RustConnection, usize), Wording> {
    let has = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if !has("DISPLAY") {
        return Err(match has("WAYLAND_DISPLAY") {
            true => say!("start.wayland"),
            false => "there is no desktop here: DISPLAY is not set".into(),
        });
    }
    x11rb::connect(None).map_err(|error| format!("the X server does not answer: {error}").into())
}

pub fn said(error: impl std::fmt::Display) -> String {
    format!("the X server refused: {error}")
}

/// Whether the server has the extensions that pictures without this app's own windows need, and
/// tells it which versions this connection speaks.
pub(crate) fn draws(connection: &RustConnection) -> Result<(), String> {
    use composite::ConnectionExt as _;
    use damage::ConnectionExt as _;
    use shm::ConnectionExt as _;
    use xfixes::ConnectionExt as _;
    connection
        .shm_query_version()
        .map_err(said)?
        .reply()
        .map_err(said)?;
    connection
        .xfixes_query_version(5, 0)
        .map_err(said)?
        .reply()
        .map_err(said)?;
    connection
        .damage_query_version(1, 1)
        .map_err(said)?
        .reply()
        .map_err(said)?;
    connection
        .composite_query_version(0, 4)
        .map_err(said)?
        .reply()
        .map_err(said)?;
    Ok(())
}
