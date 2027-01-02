use std::error::Error;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, KeyButMask,
    PropMode, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

const XDND_VERSION: u32 = 5;

static EXTERNAL_DRAG_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn external_drag_active() -> bool {
    EXTERNAL_DRAG_ACTIVE.load(Ordering::Relaxed)
}

#[derive(Clone, Copy)]
struct Atoms {
    xdnd_aware: Atom,
    xdnd_enter: Atom,
    xdnd_leave: Atom,
    xdnd_position: Atom,
    xdnd_status: Atom,
    xdnd_drop: Atom,
    xdnd_finished: Atom,
    xdnd_selection: Atom,
    xdnd_action_copy: Atom,
    xdnd_type_list: Atom,
    text_uri_list: Atom,
    utf8_string: Atom,
    text_plain_utf8: Atom,
    text_plain: Atom,
    string: Atom,
    targets: Atom,
}

fn intern<C: Connection>(conn: &C, name: &[u8]) -> Result<Atom, Box<dyn Error>> {
    Ok(conn.intern_atom(false, name)?.reply()?.atom)
}

fn intern_atoms<C: Connection>(conn: &C) -> Result<Atoms, Box<dyn Error>> {
    Ok(Atoms {
        xdnd_aware: intern(conn, b"XdndAware")?,
        xdnd_enter: intern(conn, b"XdndEnter")?,
        xdnd_leave: intern(conn, b"XdndLeave")?,
        xdnd_position: intern(conn, b"XdndPosition")?,
        xdnd_status: intern(conn, b"XdndStatus")?,
        xdnd_drop: intern(conn, b"XdndDrop")?,
        xdnd_finished: intern(conn, b"XdndFinished")?,
        xdnd_selection: intern(conn, b"XdndSelection")?,
        xdnd_action_copy: intern(conn, b"XdndActionCopy")?,
        xdnd_type_list: intern(conn, b"XdndTypeList")?,
        text_uri_list: intern(conn, b"text/uri-list")?,
        utf8_string: intern(conn, b"UTF8_STRING")?,
        text_plain_utf8: intern(conn, b"text/plain;charset=utf-8")?,
        text_plain: intern(conn, b"text/plain")?,
        string: intern(conn, b"STRING")?,
        targets: intern(conn, b"TARGETS")?,
    })
}

pub fn start_drag(window_id: u32, paths: Vec<PathBuf>) {
    if window_id == 0 || paths.is_empty() {
        return;
    }
    EXTERNAL_DRAG_ACTIVE.store(false, Ordering::Relaxed);
    let _ = std::thread::Builder::new()
        .name("xdnd-source".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            if let Err(error) = run_source(window_id, &paths) {
                eprintln!("arrastre externo: {error}");
            }
            EXTERNAL_DRAG_ACTIVE.store(false, Ordering::Relaxed);
        });
}

fn run_source(app_window: u32, paths: &[PathBuf]) -> Result<(), Box<dyn Error>> {
    let (conn, screen_num) = x11rb::connect(None)?;
    let screen = conn
        .setup()
        .roots
        .get(screen_num)
        .ok_or_else(|| std::io::Error::other("pantalla X11 no disponible"))?;
    let root = screen.root;
    let atoms = intern_atoms(&conn)?;
    let source = conn.generate_id()?;
    conn.create_window(
        screen.root_depth,
        source,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        screen.root_visual,
        &CreateWindowAux::new()
            .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY),
    )?
    .check()?;
    conn.change_property32(
        PropMode::REPLACE,
        source,
        atoms.xdnd_type_list,
        AtomEnum::ATOM,
        &[
            atoms.text_uri_list,
            atoms.utf8_string,
            atoms.text_plain_utf8,
            atoms.text_plain,
            atoms.string,
        ],
    )?
    .check()?;
    conn.set_selection_owner(source, atoms.xdnd_selection, x11rb::CURRENT_TIME)?
        .check()?;
    conn.flush()?;
    let result = run_loop(&conn, root, app_window, source, atoms, paths);
    let _ = conn.destroy_window(source);
    let _ = conn.flush();
    result
}

fn run_loop<C: Connection>(
    conn: &C,
    root: u32,
    app_window: u32,
    source: u32,
    atoms: Atoms,
    paths: &[PathBuf],
) -> Result<(), Box<dyn Error>> {
    let mut target: Option<(u32, u32)> = None;
    let mut feedback = DragFeedback::default();
    let mut last_position: Option<(u32, i16, i16)> = None;
    let mut drop_sent_at: Option<Instant> = None;
    let started = Instant::now();
    loop {
        while let Some(event) = conn.poll_for_event()? {
            process_event(
                conn,
                &atoms,
                source,
                target.map(|(window, _)| window),
                paths,
                event,
                &mut feedback,
            )?;
        }
        if let Some(drop_at) = drop_sent_at {
            if feedback
                .finished_at
                .is_some_and(|at| at.elapsed() > Duration::from_millis(250))
                || drop_at.elapsed() > Duration::from_secs(3)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        if started.elapsed() > Duration::from_secs(120) {
            break;
        }
        let pointer = conn.query_pointer(root)?.reply()?;
        let pressed = u16::from(pointer.mask) & u16::from(KeyButMask::BUTTON1) != 0;
        if !pressed {
            while let Some(event) = conn.poll_for_event()? {
                process_event(
                    conn,
                    &atoms,
                    source,
                    target.map(|(window, _)| window),
                    paths,
                    event,
                    &mut feedback,
                )?;
            }
            if let Some((current, _)) = target {
                if feedback.accepted {
                    send_xdnd_drop(conn, &atoms, source, current)?;
                    conn.flush()?;
                    drop_sent_at = Some(Instant::now());
                    continue;
                }
                send_xdnd_leave(conn, &atoms, source, current)?;
                conn.flush()?;
            }
            break;
        }
        let deepest = deepest_window(conn, root)?;
        let new_target = if deepest == app_window || is_descendant_of(conn, deepest, app_window)? {
            None
        } else {
            find_xdnd_target(conn, &atoms, deepest)?
        };
        if new_target != target {
            if let Some((old, _)) = target {
                send_xdnd_leave(conn, &atoms, source, old)?;
            }
            target = new_target;
            feedback.accepted = false;
            last_position = None;
            if target.is_some() {
                EXTERNAL_DRAG_ACTIVE.store(true, Ordering::Relaxed);
            } else {
                EXTERNAL_DRAG_ACTIVE.store(false, Ordering::Relaxed);
            }
            if let Some((new, version)) = target {
                send_xdnd_enter(conn, &atoms, source, new, version)?;
            }
            conn.flush()?;
        }
        if let Some((current, _)) = target {
            let position = (current, pointer.root_x, pointer.root_y);
            if last_position != Some(position) {
                send_xdnd_position(
                    conn,
                    &atoms,
                    source,
                    current,
                    pointer.root_x,
                    pointer.root_y,
                )?;
                conn.flush()?;
                last_position = Some(position);
            }
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    EXTERNAL_DRAG_ACTIVE.store(false, Ordering::Relaxed);
    Ok(())
}

#[derive(Default)]
struct DragFeedback {
    accepted: bool,
    finished_at: Option<Instant>,
}

fn process_event<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    source: u32,
    target: Option<u32>,
    paths: &[PathBuf],
    event: Event,
    feedback: &mut DragFeedback,
) -> Result<(), Box<dyn Error>> {
    match event {
        Event::ClientMessage(event) => {
            if event.window != source {
                return Ok(());
            }
            let data = event.data.as_data32();
            if target.is_some_and(|current| data[0] != current) {
                return Ok(());
            }
            if event.type_ == atoms.xdnd_status {
                feedback.accepted = data[1] & 1 != 0;
            } else if event.type_ == atoms.xdnd_finished {
                feedback.finished_at = Some(Instant::now());
            }
        }
        Event::SelectionRequest(event) if event.selection == atoms.xdnd_selection => {
            let _ = send_selection(conn, atoms, paths, event);
        }
        _ => {}
    }
    Ok(())
}

fn deepest_window<C: Connection>(conn: &C, root: u32) -> Result<u32, Box<dyn Error>> {
    let mut window = root;
    loop {
        let reply = conn.query_pointer(window)?.reply()?;
        if reply.child == x11rb::NONE || reply.child == window {
            return Ok(window);
        }
        window = reply.child;
    }
}

fn is_descendant_of<C: Connection>(
    conn: &C,
    mut window: u32,
    ancestor: u32,
) -> Result<bool, Box<dyn Error>> {
    while window != x11rb::NONE {
        if window == ancestor {
            return Ok(true);
        }
        let parent = conn.query_tree(window)?.reply()?.parent;
        if parent == x11rb::NONE || parent == window {
            break;
        }
        window = parent;
    }
    Ok(false)
}

fn find_xdnd_target<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    deepest: u32,
) -> Result<Option<(u32, u32)>, Box<dyn Error>> {
    let mut window = deepest;
    while window != x11rb::NONE {
        if let Some(version) = xdnd_version(conn, atoms, window)? {
            return Ok(Some((window, version)));
        }
        let parent = conn.query_tree(window)?.reply()?.parent;
        if parent == x11rb::NONE || parent == window {
            break;
        }
        window = parent;
    }
    Ok(None)
}

fn xdnd_version<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    window: u32,
) -> Result<Option<u32>, Box<dyn Error>> {
    let reply = conn
        .get_property(false, window, atoms.xdnd_aware, AtomEnum::ATOM, 0, 1)?
        .reply()?;
    if reply.type_ != u32::from(AtomEnum::ATOM) || reply.format != 32 {
        return Ok(None);
    }
    Ok(reply
        .value32()
        .and_then(|mut values| values.next())
        .filter(|&version| version > 0))
}

fn send_message<C: Connection>(
    conn: &C,
    target: u32,
    message_type: Atom,
    data: [u32; 5],
) -> Result<(), Box<dyn Error>> {
    let event = ClientMessageEvent::new(32, target, message_type, data);
    let _ = conn.send_event(false, target, EventMask::NO_EVENT, event);
    Ok(())
}

fn send_xdnd_enter<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    source: u32,
    target: u32,
    target_version: u32,
) -> Result<(), Box<dyn Error>> {
    let version = XDND_VERSION.min(target_version);
    let more_than_three = 1u32;
    let version_type = (version << 24) | more_than_three;
    send_message(
        conn,
        target,
        atoms.xdnd_enter,
        [
            source,
            version_type,
            atoms.text_uri_list,
            atoms.utf8_string,
            atoms.text_plain_utf8,
        ],
    )
}

fn send_xdnd_position<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    source: u32,
    target: u32,
    x: i16,
    y: i16,
) -> Result<(), Box<dyn Error>> {
    let position = ((x as u16 as u32) << 16) | (y as u16 as u32);
    send_message(
        conn,
        target,
        atoms.xdnd_position,
        [
            source,
            0,
            position,
            x11rb::CURRENT_TIME,
            atoms.xdnd_action_copy,
        ],
    )
}

fn send_xdnd_drop<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    source: u32,
    target: u32,
) -> Result<(), Box<dyn Error>> {
    send_message(
        conn,
        target,
        atoms.xdnd_drop,
        [source, 0, x11rb::CURRENT_TIME, 0, 0],
    )
}

fn send_xdnd_leave<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    source: u32,
    target: u32,
) -> Result<(), Box<dyn Error>> {
    send_message(conn, target, atoms.xdnd_leave, [source, 0, 0, 0, 0])
}

fn send_selection<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    paths: &[PathBuf],
    event: SelectionRequestEvent,
) -> Result<(), Box<dyn Error>> {
    let property = if event.property == x11rb::NONE {
        event.target
    } else {
        event.property
    };
    let mut wrote = false;
    if event.target == atoms.targets {
        let targets = [
            atoms.text_uri_list,
            atoms.utf8_string,
            atoms.text_plain_utf8,
            atoms.text_plain,
            atoms.string,
        ];
        conn.change_property32(
            PropMode::REPLACE,
            event.requestor,
            property,
            AtomEnum::ATOM,
            &targets,
        )?
        .check()?;
        wrote = true;
    } else if event.target == atoms.text_uri_list {
        let bytes = uri_list(paths);
        conn.change_property8(
            PropMode::REPLACE,
            event.requestor,
            property,
            atoms.text_uri_list,
            bytes.as_bytes(),
        )?
        .check()?;
        wrote = true;
    } else if event.target == atoms.utf8_string
        || event.target == atoms.text_plain_utf8
        || event.target == atoms.text_plain
        || event.target == atoms.string
    {
        let bytes = plain_list(paths);
        conn.change_property8(
            PropMode::REPLACE,
            event.requestor,
            property,
            event.target,
            bytes.as_bytes(),
        )?
        .check()?;
        wrote = true;
    }
    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: event.time,
        requestor: event.requestor,
        selection: event.selection,
        target: event.target,
        property: if wrote { property } else { x11rb::NONE },
    };
    conn.send_event(false, event.requestor, EventMask::NO_EVENT, notify)?
        .check()?;
    conn.flush()?;
    Ok(())
}

fn uri_list(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for path in paths {
        out.push_str(&file_uri(path));
        out.push_str("\r\n");
    }
    out
}

fn plain_list(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for path in paths {
        out.push_str(&path.to_string_lossy());
        out.push('\n');
    }
    out
}

fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uri_encodes_spaces_and_unicode() {
        assert_eq!(
            file_uri(Path::new("/tmp/a b/ñandú.txt")),
            "file:///tmp/a%20b/%C3%B1and%C3%BA.txt"
        );
        assert_eq!(
            file_uri(Path::new("/home/spin/100% listo.txt")),
            "file:///home/spin/100%25%20listo.txt"
        );
    }

    #[test]
    fn uri_and_plain_lists_keep_order() {
        let paths = vec![
            PathBuf::from("/tmp/uno.txt"),
            PathBuf::from("/tmp/dos archivos.txt"),
        ];
        assert_eq!(
            uri_list(&paths),
            "file:///tmp/uno.txt\r\nfile:///tmp/dos%20archivos.txt\r\n"
        );
        assert_eq!(plain_list(&paths), "/tmp/uno.txt\n/tmp/dos archivos.txt\n");
    }
}
