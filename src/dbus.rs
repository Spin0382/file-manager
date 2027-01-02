use std::error::Error;
use std::ffi::OsString;
use std::io::{Read, Write};
#[cfg(target_os = "linux")]
use std::os::linux::net::SocketAddrExt as _;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const METHOD_CALL: u8 = 1;
const METHOD_RETURN: u8 = 2;
const ERROR: u8 = 3;
const FLAG_NO_REPLY_EXPECTED: u8 = 0x1;
const FLAG_NO_AUTO_START: u8 = 0x2;
const NAME_FLAG_REPLACE_EXISTING: u32 = 0x2;
const NAME_FLAG_DO_NOT_QUEUE: u32 = 0x4;
const FDO_NAME: &str = "org.freedesktop.FileManager1";
#[cfg(test)]
const FDO_PATH: &str = "/org/freedesktop/FileManager1";
const XFCE_NAME: &str = "org.xfce.FileManager";
const XFCE_PATH: &str = "/org/xfce/FileManager";
const PORTAL_NAME: &str = "org.freedesktop.impl.portal.desktop.filemanager";
const PORTAL_REQUEST_INTERFACE: &str = "org.freedesktop.impl.portal.Request";
const PORTAL_FILE_CHOOSER_INTERFACE: &str = "org.freedesktop.impl.portal.FileChooser";
const DBUS_NAME: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    ShowFolders(Vec<PathBuf>),
    ShowItems(Vec<PathBuf>),
    ShowProperties(Vec<PathBuf>),
    Open(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    OpenFile,
    SaveFile,
    SaveFiles,
}

#[derive(Debug, Clone)]
pub struct PickerRequest {
    pub id: String,
    pub kind: PickerKind,
    pub title: String,
    pub accept_label: Option<String>,
    pub multiple: bool,
    pub directory: bool,
    pub current_folder: Option<PathBuf>,
    pub current_name: Option<String>,
    pub files: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PickerResult {
    pub id: String,
    pub response: u32,
    pub uris: Vec<String>,
}

enum Command {
    SetEnabled(bool),
    PickerResult(PickerResult),
}

static SERVICE: OnceLock<Mutex<Option<Sender<Command>>>> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);

pub fn wait_ready(timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !READY.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn start(
    requests: Arc<Mutex<Vec<Request>>>,
    portal_requests: Arc<Mutex<Vec<PickerRequest>>>,
    portal_cancels: Arc<Mutex<Vec<String>>>,
    enabled: bool,
) {
    let (tx, rx) = mpsc::channel();
    if let Ok(mut guard) = SERVICE.get_or_init(|| Mutex::new(None)).lock() {
        *guard = Some(tx);
    }
    let _ = std::thread::Builder::new()
        .name("dbus-filemanager1".into())
        .stack_size(384 * 1024)
        .spawn(move || {
            let _ = run_service(requests, portal_requests, portal_cancels, rx, enabled);
        });
}

pub fn set_enabled(enabled: bool) {
    let Some(lock) = SERVICE.get() else {
        return;
    };
    let Ok(guard) = lock.lock() else {
        return;
    };
    if let Some(tx) = guard.as_ref() {
        let _ = tx.send(Command::SetEnabled(enabled));
    }
}

pub fn complete_picker(result: PickerResult) {
    let Some(lock) = SERVICE.get() else {
        return;
    };
    let Ok(guard) = lock.lock() else {
        return;
    };
    if let Some(tx) = guard.as_ref() {
        let _ = tx.send(Command::PickerResult(result));
    }
}

fn run_service(
    requests: Arc<Mutex<Vec<Request>>>,
    portal_requests: Arc<Mutex<Vec<PickerRequest>>>,
    portal_cancels: Arc<Mutex<Vec<String>>>,
    rx: Receiver<Command>,
    enabled: bool,
) -> Result<(), Box<dyn Error>> {
    let mut stream = connect_session_bus()?;
    authenticate(&mut stream)?;
    let mut serial = 0u32;
    hello(&mut stream, &mut serial)?;
    stream.set_read_timeout(Some(Duration::from_millis(50)))?;
    let mut service = Service {
        stream,
        serial,
        requests,
        portal_requests,
        portal_cancels,
        portal_pending: Vec::new(),
        owned_fdo: false,
        owned_xfce: false,
        owned_portal: false,
        pending: Vec::new(),
        enabled,
        terminate_sent: false,
        retry_at: None,
        retry_count: 0,
    };
    if service.enabled {
        service.request_names()?;
    }
    let mut buffer = Vec::new();
    loop {
        while let Ok(command) = rx.try_recv() {
            match command {
                Command::SetEnabled(value) => service.set_enabled(value)?,
                Command::PickerResult(result) => service.finish_picker(result)?,
            }
        }
        service.tick()?;
        let mut temp = [0u8; 4096];
        match service.stream.read(&mut temp) {
            Ok(0) => break,
            Ok(n) => buffer.extend_from_slice(&temp[..n]),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(_) => break,
        }
        loop {
            let Some((message, consumed)) = parse_message(&buffer)? else {
                break;
            };
            buffer.drain(..consumed);
            service.handle_message(&message)?;
        }
    }
    Ok(())
}

struct PortalPending {
    serial: u32,
    sender: String,
    handle: String,
}

struct Service {
    stream: UnixStream,
    serial: u32,
    requests: Arc<Mutex<Vec<Request>>>,
    portal_requests: Arc<Mutex<Vec<PickerRequest>>>,
    portal_cancels: Arc<Mutex<Vec<String>>>,
    portal_pending: Vec<PortalPending>,
    owned_fdo: bool,
    owned_xfce: bool,
    owned_portal: bool,
    pending: Vec<(u32, &'static str)>,
    enabled: bool,
    terminate_sent: bool,
    retry_at: Option<Instant>,
    retry_count: u32,
}

impl Service {
    fn set_enabled(&mut self, enabled: bool) -> Result<(), Box<dyn Error>> {
        self.enabled = enabled;
        self.retry_at = None;
        self.terminate_sent = false;
        self.retry_count = 0;
        if enabled {
            if !self.owned_portal {
                READY.store(false, Ordering::Release);
            }
            if !(self.owned_fdo && self.owned_xfce && self.owned_portal) {
                self.request_names()?;
            }
        } else {
            self.release_names()?;
            self.cancel_portal_pending();
            self.owned_fdo = false;
            self.owned_xfce = false;
            self.owned_portal = false;
            self.pending.clear();
            READY.store(false, Ordering::Release);
        }
        Ok(())
    }

    fn tick(&mut self) -> Result<(), Box<dyn Error>> {
        if self.enabled
            && !(self.owned_fdo && self.owned_xfce && self.owned_portal)
            && let Some(at) = self.retry_at
            && Instant::now() >= at
        {
            self.retry_at = None;
            if self.retry_count < 6 {
                self.retry_count += 1;
                self.request_names()?;
            }
        }
        Ok(())
    }

    fn request_names(&mut self) -> Result<(), Box<dyn Error>> {
        for name in [FDO_NAME, XFCE_NAME, PORTAL_NAME] {
            let already_owned = match name {
                FDO_NAME => self.owned_fdo,
                XFCE_NAME => self.owned_xfce,
                _ => self.owned_portal,
            };
            if already_owned || self.pending.iter().any(|(_, pending)| *pending == name) {
                continue;
            }
            let mut writer = Writer::new();
            writer.write_string(name);
            writer.write_u32(NAME_FLAG_REPLACE_EXISTING | NAME_FLAG_DO_NOT_QUEUE);
            let fields = Fields {
                destination: Some(DBUS_NAME.into()),
                path: Some(DBUS_PATH.into()),
                interface: Some(DBUS_NAME.into()),
                member: Some("RequestName".into()),
                signature: Some("su".into()),
                ..Fields::default()
            };
            let serial = self.send(METHOD_CALL, 0, fields, writer.buf)?;
            self.pending.push((serial, name));
        }
        Ok(())
    }

    fn release_names(&mut self) -> Result<(), Box<dyn Error>> {
        for name in [FDO_NAME, XFCE_NAME, PORTAL_NAME] {
            let mut writer = Writer::new();
            writer.write_string(name);
            let fields = Fields {
                destination: Some(DBUS_NAME.into()),
                path: Some(DBUS_PATH.into()),
                interface: Some(DBUS_NAME.into()),
                member: Some("ReleaseName".into()),
                signature: Some("s".into()),
                ..Fields::default()
            };
            self.send(METHOD_CALL, 0, fields, writer.buf)?;
        }
        Ok(())
    }

    fn send_terminate(&mut self) -> Result<(), Box<dyn Error>> {
        let fields = Fields {
            destination: Some("org.xfce.Thunar".into()),
            path: Some(XFCE_PATH.into()),
            interface: Some("org.xfce.Thunar".into()),
            member: Some("Terminate".into()),
            ..Fields::default()
        };
        self.send(
            METHOD_CALL,
            FLAG_NO_REPLY_EXPECTED | FLAG_NO_AUTO_START,
            fields,
            Vec::new(),
        )?;
        Ok(())
    }

    fn send(
        &mut self,
        message_type: u8,
        flags: u8,
        fields: Fields,
        body: Vec<u8>,
    ) -> Result<u32, Box<dyn Error>> {
        self.serial = self.serial.wrapping_add(1).max(1);
        let serial = self.serial;
        let message = encode_message(message_type, flags, serial, &fields, &body);
        self.stream.write_all(&message)?;
        self.stream.flush()?;
        Ok(serial)
    }

    fn handle_message(&mut self, message: &Message) -> Result<(), Box<dyn Error>> {
        match message.msg_type {
            METHOD_CALL => self.handle_call(message),
            METHOD_RETURN => {
                if let Some(reply_serial) = message.fields.reply_serial {
                    self.handle_reply(reply_serial, &message.body)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn handle_call(&mut self, message: &Message) -> Result<(), Box<dyn Error>> {
        let interface = message.fields.interface.as_deref().unwrap_or("");
        let member = message.fields.member.as_deref().unwrap_or("");
        let signature = message.fields.signature.as_deref().unwrap_or("");
        if interface == "org.freedesktop.DBus.Properties" {
            return self.handle_properties(message, member);
        }
        if interface == "org.freedesktop.DBus.Introspectable" && member == "Introspect" {
            let xml = portal_introspection_xml();
            return self.send_return_with_body(message, Some("s"), string_body(&xml));
        }
        if interface == PORTAL_REQUEST_INTERFACE && member == "Close" {
            return self.handle_request_close(message);
        }
        if interface == PORTAL_FILE_CHOOSER_INTERFACE {
            return self.handle_portal_file_chooser(message, member);
        }
        match build_request(interface, member, signature, &message.body) {
            Ok(Some(request)) => {
                if let Ok(mut guard) = self.requests.lock() {
                    guard.push(request);
                }
                self.send_return(message)?;
            }
            Ok(None) => self.send_return(message)?,
            Err(error) => {
                self.send_error(message, "org.freedesktop.DBus.Error.UnknownMethod", &error)?
            }
        }
        Ok(())
    }

    fn handle_reply(&mut self, reply_serial: u32, body: &[u8]) -> Result<(), Box<dyn Error>> {
        let Some(position) = self
            .pending
            .iter()
            .position(|(serial, _)| *serial == reply_serial)
        else {
            return Ok(());
        };
        let (_, name) = self.pending.remove(position);
        let result = decode_u32_body(body)?;
        if result == 1 || result == 4 {
            match name {
                FDO_NAME => self.owned_fdo = true,
                XFCE_NAME => self.owned_xfce = true,
                PORTAL_NAME => {
                    self.owned_portal = true;
                    READY.store(true, Ordering::Release);
                }
                _ => {}
            }
        } else if result == 3 && self.enabled {
            if !self.terminate_sent {
                self.terminate_sent = true;
                self.send_terminate()?;
                self.retry_at = Some(Instant::now() + Duration::from_millis(300));
            } else if self.retry_at.is_none() {
                self.retry_at = Some(Instant::now() + Duration::from_millis(300));
            }
        }
        Ok(())
    }

    fn send_return(&mut self, call: &Message) -> Result<(), Box<dyn Error>> {
        self.send_return_with_body(call, None, Vec::new())
    }

    fn send_return_with_body(
        &mut self,
        call: &Message,
        signature: Option<&str>,
        body: Vec<u8>,
    ) -> Result<(), Box<dyn Error>> {
        if call.flags & FLAG_NO_REPLY_EXPECTED != 0 {
            return Ok(());
        }
        let Some(sender) = call.fields.sender.clone() else {
            return Ok(());
        };
        let fields = Fields {
            reply_serial: Some(call.serial),
            destination: Some(sender),
            signature: signature.map(str::to_string),
            ..Fields::default()
        };
        self.send(METHOD_RETURN, 0, fields, body)?;
        Ok(())
    }

    fn send_error(
        &mut self,
        call: &Message,
        error_name: &str,
        text: &str,
    ) -> Result<(), Box<dyn Error>> {
        if call.flags & FLAG_NO_REPLY_EXPECTED != 0 {
            return Ok(());
        }
        let Some(sender) = call.fields.sender.clone() else {
            return Ok(());
        };
        let mut writer = Writer::new();
        writer.write_string(text);
        let fields = Fields {
            error_name: Some(error_name.into()),
            reply_serial: Some(call.serial),
            destination: Some(sender),
            signature: Some("s".into()),
            ..Fields::default()
        };
        self.send(ERROR, 0, fields, writer.buf)?;
        Ok(())
    }

    fn cancel_portal_pending(&mut self) {
        let pending = std::mem::take(&mut self.portal_pending);
        for call in pending {
            let _ = self.send_picker_reply(&call, 1, Vec::new());
            if let Ok(mut guard) = self.portal_cancels.lock() {
                guard.push(call.handle);
            }
        }
    }

    fn finish_picker(&mut self, result: PickerResult) -> Result<(), Box<dyn Error>> {
        let Some(position) = self
            .portal_pending
            .iter()
            .position(|pending| pending.handle == result.id)
        else {
            return Ok(());
        };
        let call = self.portal_pending.remove(position);
        self.send_picker_reply(&call, result.response, result.uris)?;
        Ok(())
    }

    fn send_picker_reply(
        &mut self,
        call: &PortalPending,
        response: u32,
        uris: Vec<String>,
    ) -> Result<(), Box<dyn Error>> {
        let body = picker_reply_body(response, &uris);
        let fields = Fields {
            reply_serial: Some(call.serial),
            destination: Some(call.sender.clone()),
            signature: Some("ua{sv}".into()),
            ..Fields::default()
        };
        self.send(METHOD_RETURN, 0, fields, body)?;
        Ok(())
    }

    fn handle_portal_file_chooser(
        &mut self,
        message: &Message,
        member: &str,
    ) -> Result<(), Box<dyn Error>> {
        let kind = match member {
            "OpenFile" => PickerKind::OpenFile,
            "SaveFile" => PickerKind::SaveFile,
            "SaveFiles" => PickerKind::SaveFiles,
            _ => {
                self.send_error(
                    message,
                    "org.freedesktop.DBus.Error.UnknownMethod",
                    &format!("método de portal no soportado: {member}"),
                )?;
                return Ok(());
            }
        };
        match decode_portal_call(&message.body) {
            Ok((handle, _app_id, _parent_window, title, options)) => {
                let request = PickerRequest {
                    id: handle.clone(),
                    kind,
                    title,
                    accept_label: options.accept_label,
                    multiple: options.multiple,
                    directory: options.directory,
                    current_folder: options.current_folder,
                    current_name: options.current_name,
                    files: options.files,
                };
                if let Some(sender) = message.fields.sender.clone() {
                    self.portal_pending.push(PortalPending {
                        serial: message.serial,
                        sender,
                        handle,
                    });
                    if let Ok(mut guard) = self.portal_requests.lock() {
                        guard.push(request);
                    }
                }
            }
            Err(error) => {
                self.send_error(message, "org.freedesktop.DBus.Error.InvalidArgs", &error)?;
            }
        }
        Ok(())
    }

    fn handle_request_close(&mut self, message: &Message) -> Result<(), Box<dyn Error>> {
        let path = message.fields.path.clone().unwrap_or_default();
        let canceled = self
            .portal_pending
            .iter()
            .position(|pending| pending.handle == path)
            .map(|position| self.portal_pending.remove(position));
        self.send_return(message)?;
        if let Some(call) = canceled {
            self.send_picker_reply(&call, 1, Vec::new())?;
            if let Ok(mut guard) = self.portal_cancels.lock() {
                guard.push(call.handle);
            }
        }
        Ok(())
    }

    fn handle_properties(&mut self, message: &Message, member: &str) -> Result<(), Box<dyn Error>> {
        let mut reader = Reader::new(&message.body);
        match member {
            "Get" => {
                let interface = match reader.read_string() {
                    Ok(interface) => interface,
                    Err(error) => {
                        self.send_error(
                            message,
                            "org.freedesktop.DBus.Error.InvalidArgs",
                            &error.to_string(),
                        )?;
                        return Ok(());
                    }
                };
                let property = match reader.read_string() {
                    Ok(property) => property,
                    Err(error) => {
                        self.send_error(
                            message,
                            "org.freedesktop.DBus.Error.InvalidArgs",
                            &error.to_string(),
                        )?;
                        return Ok(());
                    }
                };
                if interface == PORTAL_REQUEST_INTERFACE && property == "version" {
                    let mut writer = Writer::new();
                    writer.write_signature("u");
                    writer.write_u32(2);
                    self.send_return_with_body(message, Some("v"), writer.buf)?;
                } else {
                    self.send_error(
                        message,
                        "org.freedesktop.DBus.Error.UnknownProperty",
                        &format!("propiedad no encontrada: {interface}.{property}"),
                    )?;
                }
                Ok(())
            }
            "GetAll" => {
                let interface = match reader.read_string() {
                    Ok(interface) => interface,
                    Err(error) => {
                        self.send_error(
                            message,
                            "org.freedesktop.DBus.Error.InvalidArgs",
                            &error.to_string(),
                        )?;
                        return Ok(());
                    }
                };
                let mut writer = Writer::new();
                if interface == PORTAL_REQUEST_INTERFACE {
                    write_vardict_u32(&mut writer, "version", 2);
                } else {
                    write_empty_vardict(&mut writer);
                }
                self.send_return_with_body(message, Some("a{sv}"), writer.buf)?;
                Ok(())
            }
            _ => {
                self.send_error(
                    message,
                    "org.freedesktop.DBus.Error.UnknownMethod",
                    &format!("método de propiedades no soportado: {member}"),
                )?;
                Ok(())
            }
        }
    }
}

fn build_request(
    interface: &str,
    member: &str,
    signature: &str,
    body: &[u8],
) -> Result<Option<Request>, String> {
    let args = decode_body(signature, body)?;
    match (interface, member) {
        (FDO_NAME, "ShowFolders") => {
            let uris = arg_strings(&args, 0)?;
            let _startup = arg_string(&args, 1)?;
            Ok(Some(Request::ShowFolders(paths_from_uris(uris))))
        }
        (FDO_NAME, "ShowItems") => {
            let uris = arg_strings(&args, 0)?;
            let _startup = arg_string(&args, 1)?;
            Ok(Some(Request::ShowItems(paths_from_uris(uris))))
        }
        (FDO_NAME, "ShowItemProperties") => {
            let uris = arg_strings(&args, 0)?;
            let _startup = arg_string(&args, 1)?;
            Ok(Some(Request::ShowProperties(paths_from_uris(uris))))
        }
        (XFCE_NAME, "DisplayFolder") => {
            let uri = arg_string(&args, 0)?;
            let _display = arg_string(&args, 1)?;
            let _startup = arg_string(&args, 2)?;
            Ok(Some(Request::ShowFolders(
                uri_to_path(uri).into_iter().collect(),
            )))
        }
        (XFCE_NAME, "DisplayFolderAndSelect") => {
            let uri = arg_string(&args, 0)?;
            let filename = arg_string(&args, 1)?;
            let _display = arg_string(&args, 2)?;
            let _startup = arg_string(&args, 3)?;
            let Some(folder) = uri_to_path(uri) else {
                return Ok(None);
            };
            let path = if filename.is_empty() {
                folder
            } else {
                folder.join(filename)
            };
            Ok(Some(Request::ShowItems(vec![path])))
        }
        (XFCE_NAME, "DisplayFileProperties") => {
            let uri = arg_string(&args, 0)?;
            let _display = arg_string(&args, 1)?;
            let _startup = arg_string(&args, 2)?;
            Ok(Some(Request::ShowProperties(
                uri_to_path(uri).into_iter().collect(),
            )))
        }
        (XFCE_NAME, "Launch") => {
            let uri = arg_string(&args, 0)?;
            let _display = arg_string(&args, 1)?;
            let _startup = arg_string(&args, 2)?;
            Ok(Some(Request::Open(uri_to_path(uri).into_iter().collect())))
        }
        _ => Err(format!("método D-Bus no soportado: {interface}.{member}")),
    }
}

fn paths_from_uris(uris: &[String]) -> Vec<PathBuf> {
    uris.iter().filter_map(|uri| uri_to_path(uri)).collect()
}

fn arg_string(args: &[Value], index: usize) -> Result<&str, String> {
    match args.get(index) {
        Some(Value::String(value)) => Ok(value),
        _ => Err(format!("argumento {index} debe ser texto")),
    }
}

fn arg_strings(args: &[Value], index: usize) -> Result<&[String], String> {
    match args.get(index) {
        Some(Value::Strings(values)) => Ok(values),
        _ => Err(format!("argumento {index} debe ser lista de textos")),
    }
}

fn decode_u32_body(body: &[u8]) -> Result<u32, Box<dyn Error>> {
    Reader::new(body).read_u32()
}

#[derive(Debug, Default)]
struct PortalOptions {
    accept_label: Option<String>,
    multiple: bool,
    directory: bool,
    current_folder: Option<PathBuf>,
    current_name: Option<String>,
    files: Vec<String>,
}

fn string_body(text: &str) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.write_string(text);
    writer.buf
}

fn portal_introspection_xml() -> String {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<node>
  <interface name="org.freedesktop.impl.portal.FileChooser">
    <method name="OpenFile">
      <arg type="o" name="handle" direction="in"/>
      <arg type="s" name="app_id" direction="in"/>
      <arg type="s" name="parent_window" direction="in"/>
      <arg type="s" name="title" direction="in"/>
      <arg type="a{sv}" name="options" direction="in"/>
      <arg type="u" name="response" direction="out"/>
      <arg type="a{sv}" name="results" direction="out"/>
    </method>
    <method name="SaveFile">
      <arg type="o" name="handle" direction="in"/>
      <arg type="s" name="app_id" direction="in"/>
      <arg type="s" name="parent_window" direction="in"/>
      <arg type="s" name="title" direction="in"/>
      <arg type="a{sv}" name="options" direction="in"/>
      <arg type="u" name="response" direction="out"/>
      <arg type="a{sv}" name="results" direction="out"/>
    </method>
    <method name="SaveFiles">
      <arg type="o" name="handle" direction="in"/>
      <arg type="s" name="app_id" direction="in"/>
      <arg type="s" name="parent_window" direction="in"/>
      <arg type="s" name="title" direction="in"/>
      <arg type="a{sv}" name="options" direction="in"/>
      <arg type="u" name="response" direction="out"/>
      <arg type="a{sv}" name="results" direction="out"/>
    </method>
  </interface>
  <interface name="org.freedesktop.impl.portal.Request">
    <method name="Close"/>
    <property name="version" type="u" access="read"/>
  </interface>
</node>
"#
    .to_string()
}

fn decode_portal_call(
    body: &[u8],
) -> Result<(String, String, String, String, PortalOptions), String> {
    let mut reader = Reader::new(body);
    let handle = reader.read_string().map_err(|error| error.to_string())?;
    let app_id = reader.read_string().map_err(|error| error.to_string())?;
    let parent_window = reader.read_string().map_err(|error| error.to_string())?;
    let title = reader.read_string().map_err(|error| error.to_string())?;
    let options = read_portal_options(&mut reader)?;
    Ok((handle, app_id, parent_window, title, options))
}

fn read_portal_options(reader: &mut Reader) -> Result<PortalOptions, String> {
    reader.align(4);
    let len = reader.read_u32().map_err(|error| error.to_string())? as usize;
    let end = reader
        .pos
        .checked_add(len)
        .ok_or_else(|| "opciones D-Bus demasiado grandes".to_string())?;
    if end > reader.buf.len() {
        return Err("opciones D-Bus truncadas".into());
    }
    let mut options = PortalOptions::default();
    while reader.pos < end {
        reader.align(8);
        if reader.pos >= end {
            break;
        }
        let key = reader.read_string().map_err(|error| error.to_string())?;
        let signature = reader.read_signature().map_err(|error| error.to_string())?;
        let (_, tail) = split_one_type(&signature)?;
        if !tail.is_empty() {
            return Err(format!("firma de opción D-Bus no soportada: {signature}"));
        }
        match (key.as_str(), signature.as_str()) {
            ("accept_label", "s") => {
                options.accept_label =
                    Some(reader.read_string().map_err(|error| error.to_string())?);
            }
            ("multiple", "b") => {
                options.multiple = reader.read_u32().map_err(|error| error.to_string())? != 0;
            }
            ("directory", "b") => {
                options.directory = reader.read_u32().map_err(|error| error.to_string())? != 0;
            }
            ("current_folder", "ay") => {
                let bytes = reader
                    .read_byte_array()
                    .map_err(|error| error.to_string())?;
                options.current_folder = Some(bytes_to_path(bytes));
            }
            ("current_name", "s") => {
                options.current_name =
                    Some(reader.read_string().map_err(|error| error.to_string())?);
            }
            ("current_file", "ay") => {
                let bytes = reader
                    .read_byte_array()
                    .map_err(|error| error.to_string())?;
                let path = bytes_to_path(bytes);
                if options.current_folder.is_none() {
                    options.current_folder = path.parent().map(|parent| parent.to_path_buf());
                }
                if options.current_name.is_none() {
                    options.current_name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(str::to_string);
                }
            }
            ("files", "aay") => {
                let files = reader
                    .read_byte_arrays()
                    .map_err(|error| error.to_string())?;
                options.files = files.into_iter().map(bytes_to_string).collect();
            }
            _ => reader.skip_type(&signature)?,
        }
    }
    reader.pos = end;
    Ok(options)
}

fn bytes_to_path(mut bytes: Vec<u8>) -> PathBuf {
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    PathBuf::from(OsString::from_vec(bytes))
}

fn bytes_to_string(mut bytes: Vec<u8>) -> String {
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn one_type_len(bytes: &[u8]) -> Result<usize, String> {
    if bytes.is_empty() {
        return Err("firma D-Bus vacía".into());
    }
    match bytes[0] {
        b'a' => Ok(1 + one_type_len(&bytes[1..])?),
        b'(' | b'{' => {
            let open = bytes[0];
            let close = if open == b'(' { b')' } else { b'}' };
            let mut depth = 0usize;
            for (index, &byte) in bytes.iter().enumerate() {
                if byte == open {
                    depth += 1;
                } else if byte == close {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Ok(index + 1);
                    }
                }
            }
            Err("firma D-Bus sin cierre".into())
        }
        b'y' | b'b' | b'n' | b'q' | b'i' | b'u' | b'x' | b't' | b'd' | b's' | b'o' | b'g'
        | b'h' | b'v' => Ok(1),
        other => Err(format!("tipo D-Bus no soportado: {}", other as char)),
    }
}

fn split_one_type(signature: &str) -> Result<(&str, &str), String> {
    let len = one_type_len(signature.as_bytes())?;
    Ok((&signature[..len], &signature[len..]))
}

fn write_string_array(writer: &mut Writer, values: &[String]) {
    let mut data = Writer::new();
    for value in values {
        data.write_string(value);
    }
    writer.align(4);
    writer.write_u32(data.buf.len() as u32);
    writer.buf.extend_from_slice(&data.buf);
}

fn write_empty_vardict(writer: &mut Writer) {
    writer.align(4);
    writer.write_u32(0);
}

fn write_vardict_u32(writer: &mut Writer, key: &str, value: u32) {
    writer.align(4);
    let length_pos = writer.buf.len();
    writer.buf.extend_from_slice(&0u32.to_le_bytes());
    let data_start = writer.buf.len();
    writer.align(8);
    writer.write_string(key);
    writer.write_signature("u");
    writer.align(4);
    writer.write_u32(value);
    let len = (writer.buf.len() - data_start) as u32;
    writer.buf[length_pos..length_pos + 4].copy_from_slice(&len.to_le_bytes());
}

fn write_vardict_uris(writer: &mut Writer, uris: &[String]) {
    writer.align(4);
    let length_pos = writer.buf.len();
    writer.buf.extend_from_slice(&0u32.to_le_bytes());
    let data_start = writer.buf.len();
    writer.align(8);
    writer.write_string("uris");
    writer.write_signature("as");
    writer.align(4);
    write_string_array(writer, uris);
    let len = (writer.buf.len() - data_start) as u32;
    writer.buf[length_pos..length_pos + 4].copy_from_slice(&len.to_le_bytes());
}

fn picker_reply_body(response: u32, uris: &[String]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.write_u32(response);
    if response == 0 {
        write_vardict_uris(&mut writer, uris);
    } else {
        write_empty_vardict(&mut writer);
    }
    writer.buf
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Fields {
    path: Option<String>,
    interface: Option<String>,
    member: Option<String>,
    error_name: Option<String>,
    reply_serial: Option<u32>,
    destination: Option<String>,
    sender: Option<String>,
    signature: Option<String>,
}

#[derive(Debug)]
struct Message {
    msg_type: u8,
    flags: u8,
    serial: u32,
    fields: Fields,
    body: Vec<u8>,
}

#[derive(Debug)]
enum Value {
    String(String),
    Strings(Vec<String>),
}

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn align(&mut self, step: usize) {
        while !self.buf.len().is_multiple_of(step) {
            self.buf.push(0);
        }
    }

    fn write_u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    fn write_u32(&mut self, value: u32) {
        self.align(4);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn write_signature(&mut self, value: &str) {
        self.write_u8(value.len() as u8);
        self.buf.extend_from_slice(value.as_bytes());
        self.buf.push(0);
    }

    fn write_string(&mut self, value: &str) {
        self.align(4);
        self.write_u32(value.len() as u32);
        self.buf.extend_from_slice(value.as_bytes());
        self.buf.push(0);
    }

    fn write_field_string(&mut self, code: u8, variant: char, value: &str) {
        self.align(8);
        self.write_u8(code);
        self.write_signature(&variant.to_string());
        self.align(alignment(variant));
        if variant == 'g' {
            self.write_signature(value);
        } else {
            self.write_string(value);
        }
    }

    fn write_field_u32(&mut self, code: u8, value: u32) {
        self.align(8);
        self.write_u8(code);
        self.write_signature("u");
        self.align(4);
        self.write_u32(value);
    }
}

fn encode_message(
    message_type: u8,
    flags: u8,
    serial: u32,
    fields: &Fields,
    body: &[u8],
) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.buf.resize(16, 0);
    if let Some(path) = fields.path.as_deref() {
        writer.write_field_string(1, 'o', path);
    }
    if let Some(interface) = fields.interface.as_deref() {
        writer.write_field_string(2, 's', interface);
    }
    if let Some(member) = fields.member.as_deref() {
        writer.write_field_string(3, 's', member);
    }
    if let Some(error_name) = fields.error_name.as_deref() {
        writer.write_field_string(4, 's', error_name);
    }
    if let Some(reply_serial) = fields.reply_serial {
        writer.write_field_u32(5, reply_serial);
    }
    if let Some(destination) = fields.destination.as_deref() {
        writer.write_field_string(6, 's', destination);
    }
    if let Some(sender) = fields.sender.as_deref() {
        writer.write_field_string(7, 's', sender);
    }
    if let Some(signature) = fields.signature.as_deref() {
        writer.write_field_string(8, 'g', signature);
    }
    let fields_len = (writer.buf.len() - 16) as u32;
    writer.align(8);
    writer.buf.extend_from_slice(body);
    writer.buf[0] = b'l';
    writer.buf[1] = message_type;
    writer.buf[2] = flags;
    writer.buf[3] = 1;
    writer.buf[4..8].copy_from_slice(&(body.len() as u32).to_le_bytes());
    writer.buf[8..12].copy_from_slice(&serial.to_le_bytes());
    writer.buf[12..16].copy_from_slice(&fields_len.to_le_bytes());
    writer.buf
}

fn parse_message(buffer: &[u8]) -> Result<Option<(Message, usize)>, Box<dyn Error>> {
    if buffer.len() < 16 {
        return Ok(None);
    }
    if buffer[0] != b'l' {
        return Err("orden de bytes D-Bus no soportado".into());
    }
    if buffer[3] != 1 {
        return Err("versión de protocolo D-Bus no soportada".into());
    }
    let message_type = buffer[1];
    let flags = buffer[2];
    let body_len = u32::from_le_bytes([buffer[4], buffer[5], buffer[6], buffer[7]]) as usize;
    let serial = u32::from_le_bytes([buffer[8], buffer[9], buffer[10], buffer[11]]);
    let fields_len = u32::from_le_bytes([buffer[12], buffer[13], buffer[14], buffer[15]]) as usize;
    let fields_end = 16usize
        .checked_add(fields_len)
        .ok_or("cabecera D-Bus demasiado grande")?;
    let padding = (8 - (fields_end % 8)) % 8;
    let body_start = fields_end
        .checked_add(padding)
        .ok_or("cabecera D-Bus demasiado grande")?;
    let total = body_start
        .checked_add(body_len)
        .ok_or("mensaje D-Bus demasiado grande")?;
    if buffer.len() < total {
        return Ok(None);
    }
    let fields = parse_fields(buffer, fields_len)?;
    let body = buffer[body_start..total].to_vec();
    Ok(Some((
        Message {
            msg_type: message_type,
            flags,
            serial,
            fields,
            body,
        },
        total,
    )))
}

fn parse_fields(buffer: &[u8], fields_len: usize) -> Result<Fields, Box<dyn Error>> {
    let end = 16 + fields_len;
    let mut reader = Reader {
        buf: buffer,
        pos: 16,
    };
    let mut fields = Fields::default();
    while reader.pos < end {
        reader.align(8);
        if reader.pos >= end {
            break;
        }
        let code = reader.read_u8()?;
        let signature = reader.read_signature()?;
        let first = signature
            .chars()
            .next()
            .ok_or("firma de campo D-Bus vacía")?;
        reader.align(alignment(first));
        match code {
            1 => fields.path = Some(reader.read_string()?),
            2 => fields.interface = Some(reader.read_string()?),
            3 => fields.member = Some(reader.read_string()?),
            4 => fields.error_name = Some(reader.read_string()?),
            5 => fields.reply_serial = Some(reader.read_u32()?),
            6 => fields.destination = Some(reader.read_string()?),
            7 => fields.sender = Some(reader.read_string()?),
            8 => fields.signature = Some(reader.read_signature()?),
            9 => {
                let _ = reader.read_u32()?;
            }
            _ => return Err(format!("campo de cabecera D-Bus desconocido: {code}").into()),
        }
    }
    Ok(fields)
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn align(&mut self, step: usize) {
        let padding = (step - (self.pos % step)) % step;
        self.pos += padding;
    }

    fn read_u8(&mut self) -> Result<u8, Box<dyn Error>> {
        let byte = *self.buf.get(self.pos).ok_or("mensaje D-Bus truncado")?;
        self.pos += 1;
        Ok(byte)
    }

    fn read_u32(&mut self) -> Result<u32, Box<dyn Error>> {
        self.align(4);
        let bytes = self
            .buf
            .get(self.pos..self.pos + 4)
            .ok_or("mensaje D-Bus truncado")?;
        self.pos += 4;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_signature(&mut self) -> Result<String, Box<dyn Error>> {
        let len = self.read_u8()? as usize;
        let bytes = self
            .buf
            .get(self.pos..self.pos + len)
            .ok_or("firma D-Bus truncada")?;
        self.pos += len;
        let nul = self.read_u8()?;
        if nul != 0 {
            return Err("firma D-Bus sin terminador".into());
        }
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn read_string(&mut self) -> Result<String, Box<dyn Error>> {
        self.align(4);
        let len = self.read_u32()? as usize;
        let bytes = self
            .buf
            .get(self.pos..self.pos + len)
            .ok_or("texto D-Bus truncado")?;
        self.pos += len;
        let nul = self.read_u8()?;
        if nul != 0 {
            return Err("texto D-Bus sin terminador".into());
        }
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn read_string_array(&mut self) -> Result<Vec<String>, Box<dyn Error>> {
        self.align(4);
        let len = self.read_u32()? as usize;
        let end = self
            .pos
            .checked_add(len)
            .ok_or("lista D-Bus demasiado grande")?;
        if end > self.buf.len() {
            return Err("lista D-Bus truncada".into());
        }
        let mut values = Vec::new();
        while self.pos < end {
            self.align(4);
            if self.pos >= end {
                break;
            }
            values.push(self.read_string()?);
        }
        self.pos = end;
        Ok(values)
    }

    fn read_byte_array(&mut self) -> Result<Vec<u8>, Box<dyn Error>> {
        self.align(4);
        let len = self.read_u32()? as usize;
        let end = self
            .pos
            .checked_add(len)
            .ok_or("lista de bytes D-Bus demasiado grande")?;
        let bytes = self
            .buf
            .get(self.pos..end)
            .ok_or("lista de bytes D-Bus truncada")?
            .to_vec();
        self.pos = end;
        Ok(bytes)
    }

    fn read_byte_arrays(&mut self) -> Result<Vec<Vec<u8>>, Box<dyn Error>> {
        self.align(4);
        let len = self.read_u32()? as usize;
        let end = self
            .pos
            .checked_add(len)
            .ok_or("lista D-Bus demasiado grande")?;
        if end > self.buf.len() {
            return Err("lista D-Bus truncada".into());
        }
        let mut values = Vec::new();
        while self.pos < end {
            self.align(4);
            if self.pos >= end {
                break;
            }
            values.push(self.read_byte_array()?);
        }
        self.pos = end;
        Ok(values)
    }

    fn skip_type(&mut self, signature: &str) -> Result<(), String> {
        let (first, rest) = split_one_type(signature)?;
        if !rest.is_empty() {
            return Err(format!("firma D-Bus no soportada: {signature}"));
        }
        self.skip_one_type(first)
    }

    fn skip_one_type(&mut self, ty: &str) -> Result<(), String> {
        let bytes = ty.as_bytes();
        if bytes.is_empty() {
            return Err("firma D-Bus vacía".into());
        }
        match bytes[0] {
            b'y' => {
                self.ensure(1)?;
                self.pos += 1;
            }
            b'n' | b'q' => {
                self.align(2);
                self.ensure(2)?;
                self.pos += 2;
            }
            b'b' | b'i' | b'u' | b'h' => {
                self.read_u32().map_err(|error| error.to_string())?;
            }
            b'x' | b't' | b'd' => {
                self.align(8);
                self.ensure(8)?;
                self.pos += 8;
            }
            b's' | b'o' => {
                self.read_string().map_err(|error| error.to_string())?;
            }
            b'g' => {
                self.read_signature().map_err(|error| error.to_string())?;
            }
            b'v' => {
                let signature = self.read_signature().map_err(|error| error.to_string())?;
                self.skip_type(&signature)?;
            }
            b'a' => {
                let element = &ty[1..];
                self.align(4);
                let len = self.read_u32().map_err(|error| error.to_string())? as usize;
                let end = self
                    .pos
                    .checked_add(len)
                    .ok_or_else(|| "lista D-Bus demasiado grande".to_string())?;
                if end > self.buf.len() {
                    return Err("lista D-Bus truncada".into());
                }
                while self.pos < end {
                    self.skip_one_type(element)?;
                }
                self.pos = end;
            }
            b'(' | b'{' => {
                let inner = &ty[1..ty.len() - 1];
                self.align(8);
                let mut rest = inner;
                while !rest.is_empty() {
                    let (first, tail) = split_one_type(rest)?;
                    self.skip_one_type(first)?;
                    rest = tail;
                }
            }
            other => return Err(format!("tipo D-Bus no soportado: {}", other as char)),
        }
        Ok(())
    }

    fn ensure(&self, len: usize) -> Result<(), String> {
        if self
            .pos
            .checked_add(len)
            .is_some_and(|end| end <= self.buf.len())
        {
            Ok(())
        } else {
            Err("mensaje D-Bus truncado".into())
        }
    }
}

fn alignment(signature: char) -> usize {
    match signature {
        'y' | 'g' | 'v' => 1,
        'n' | 'q' => 2,
        'b' | 'i' | 'u' | 'h' | 's' | 'o' | 'a' => 4,
        'x' | 't' | 'd' => 8,
        _ => 4,
    }
}

fn decode_body(signature: &str, body: &[u8]) -> Result<Vec<Value>, String> {
    let mut reader = Reader::new(body);
    let mut chars = signature.chars().peekable();
    let mut values = Vec::new();
    while let Some(ch) = chars.next() {
        match ch {
            's' => values.push(Value::String(
                reader.read_string().map_err(|error| error.to_string())?,
            )),
            'a' => {
                if chars.peek() != Some(&'s') {
                    return Err("tipo de lista D-Bus no soportado".into());
                }
                chars.next();
                values.push(Value::Strings(
                    reader
                        .read_string_array()
                        .map_err(|error| error.to_string())?,
                ));
            }
            _ => return Err(format!("tipo D-Bus no soportado: {ch}")),
        }
    }
    Ok(values)
}

fn connect_session_bus() -> Result<UnixStream, Box<dyn Error>> {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS")
        .unwrap_or_else(|_| format!("unix:path=/run/user/{}/bus", unsafe { libc::getuid() }));
    for entry in address.split(';') {
        let Some(rest) = entry.strip_prefix("unix:") else {
            continue;
        };
        let mut path = None;
        let mut abstract_name = None;
        for pair in rest.split(',') {
            if let Some(value) = pair.strip_prefix("path=") {
                path = Some(String::from_utf8_lossy(&percent_decode(value)).into_owned());
            } else if let Some(value) = pair.strip_prefix("abstract=") {
                abstract_name = Some(String::from_utf8_lossy(&percent_decode(value)).into_owned());
            }
        }
        if let Some(path) = path
            && let Ok(stream) = UnixStream::connect(path)
        {
            return Ok(stream);
        }
        #[cfg(target_os = "linux")]
        if let Some(name) = abstract_name
            && let Ok(address) = SocketAddr::from_abstract_name(name.as_bytes())
            && let Ok(stream) = UnixStream::connect_addr(&address)
        {
            return Ok(stream);
        }
    }
    Err("no se encontró el bus de sesión D-Bus".into())
}

fn authenticate(stream: &mut UnixStream) -> Result<(), Box<dyn Error>> {
    let uid = unsafe { libc::getuid() }.to_string();
    let mut hex = String::new();
    for byte in uid.bytes() {
        hex.push_str(&format!("{byte:02x}"));
    }
    stream.write_all(b"\0AUTH EXTERNAL ")?;
    stream.write_all(hex.as_bytes())?;
    stream.write_all(b"\r\n")?;
    stream.flush()?;
    let line = read_auth_line(stream)?;
    if !line.starts_with("OK ") {
        return Err(format!("autenticación D-Bus rechazada: {line}").into());
    }
    stream.write_all(b"BEGIN\r\n")?;
    stream.flush()?;
    Ok(())
}

fn read_auth_line(stream: &mut UnixStream) -> Result<String, Box<dyn Error>> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte)?;
        if byte[0] == b'\n' {
            break;
        }
        if byte[0] != b'\r' {
            line.push(byte[0]);
        }
        if line.len() > 4096 {
            return Err("respuesta de autenticación D-Bus demasiado larga".into());
        }
    }
    Ok(String::from_utf8_lossy(&line).into_owned())
}

fn hello(stream: &mut UnixStream, serial: &mut u32) -> Result<(), Box<dyn Error>> {
    let fields = Fields {
        destination: Some(DBUS_NAME.into()),
        path: Some(DBUS_PATH.into()),
        interface: Some(DBUS_NAME.into()),
        member: Some("Hello".into()),
        ..Fields::default()
    };
    *serial = serial.wrapping_add(1).max(1);
    let message = encode_message(METHOD_CALL, 0, *serial, &fields, &[]);
    stream.write_all(&message)?;
    stream.flush()?;
    let reply = read_message_blocking(stream)?;
    if reply.msg_type != METHOD_RETURN {
        return Err("Hello de D-Bus no devolvió un nombre único".into());
    }
    Ok(())
}

fn read_message_blocking(stream: &mut UnixStream) -> Result<Message, Box<dyn Error>> {
    let mut header = [0u8; 16];
    stream.read_exact(&mut header)?;
    if header[0] != b'l' || header[3] != 1 {
        return Err("cabecera D-Bus no soportada".into());
    }
    let body_len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    let fields_len = u32::from_le_bytes([header[12], header[13], header[14], header[15]]) as usize;
    let fields_end = 16usize
        .checked_add(fields_len)
        .ok_or("cabecera D-Bus demasiado grande")?;
    let padding = (8 - (fields_end % 8)) % 8;
    let total = fields_end
        .checked_add(padding)
        .and_then(|value| value.checked_add(body_len))
        .ok_or("mensaje D-Bus demasiado grande")?;
    let mut buffer = vec![0u8; total];
    buffer[..16].copy_from_slice(&header);
    stream.read_exact(&mut buffer[16..])?;
    let Some((message, _)) = parse_message(&buffer)? else {
        return Err("mensaje D-Bus incompleto".into());
    };
    Ok(message)
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    if let Some(rest) = uri.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        if !rest.starts_with('/') {
            return None;
        }
        Some(PathBuf::from(OsString::from_vec(percent_decode(rest))))
    } else if uri.starts_with('/') {
        Some(PathBuf::from(uri))
    } else {
        None
    }
}

fn percent_decode(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            output.push((high << 4) | low);
            index += 3;
            continue;
        }
        output.push(bytes[index]);
        index += 1;
    }
    output
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_show_items(uris: &[&str]) -> Vec<u8> {
        let mut writer = Writer::new();
        let array_start = {
            writer.align(4);
            let position = writer.buf.len();
            writer.buf.extend_from_slice(&0u32.to_le_bytes());
            position
        };
        let data_start = writer.buf.len();
        for uri in uris {
            writer.write_string(uri);
        }
        let data_len = (writer.buf.len() - data_start) as u32;
        writer.buf[array_start..array_start + 4].copy_from_slice(&data_len.to_le_bytes());
        writer.write_string("startup-1");
        writer.buf
    }

    #[test]
    fn parses_encoded_method_call_header_and_body() {
        let body = encode_show_items(&["file:///tmp/a b", "file:///tmp/c"]);
        let fields = Fields {
            path: Some(FDO_PATH.into()),
            interface: Some(FDO_NAME.into()),
            member: Some("ShowItems".into()),
            destination: Some(FDO_NAME.into()),
            signature: Some("ass".into()),
            ..Fields::default()
        };
        let bytes = encode_message(METHOD_CALL, 0, 7, &fields, &body);
        let (message, consumed) = parse_message(&bytes).unwrap().unwrap();
        assert_eq!(consumed, bytes.len());
        assert_eq!(message.msg_type, METHOD_CALL);
        assert_eq!(message.serial, 7);
        assert_eq!(message.fields.path.as_deref(), Some(FDO_PATH));
        assert_eq!(message.fields.interface.as_deref(), Some(FDO_NAME));
        assert_eq!(message.fields.member.as_deref(), Some("ShowItems"));
        assert_eq!(message.fields.destination.as_deref(), Some(FDO_NAME));
        assert_eq!(message.fields.signature.as_deref(), Some("ass"));
        assert_eq!(message.body, body);
        let request = build_request(FDO_NAME, "ShowItems", "ass", &message.body)
            .unwrap()
            .unwrap();
        assert_eq!(
            request,
            Request::ShowItems(vec![PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/c"),])
        );
    }

    #[test]
    fn parses_reply_serial_and_u32_body() {
        let mut writer = Writer::new();
        writer.write_u32(1);
        let fields = Fields {
            reply_serial: Some(3),
            destination: Some(":1.2".into()),
            sender: Some(DBUS_NAME.into()),
            signature: Some("u".into()),
            ..Fields::default()
        };
        let bytes = encode_message(METHOD_RETURN, 0, 9, &fields, &writer.buf);
        let (message, _) = parse_message(&bytes).unwrap().unwrap();
        assert_eq!(message.msg_type, METHOD_RETURN);
        assert_eq!(message.fields.reply_serial, Some(3));
        assert_eq!(message.fields.sender.as_deref(), Some(DBUS_NAME));
        assert_eq!(decode_u32_body(&message.body).unwrap(), 1);
    }

    #[test]
    fn decodes_xfce_folder_and_select_request() {
        let mut writer = Writer::new();
        writer.write_string("file:///tmp/Carpeta%20Uno");
        writer.write_string("archivo%20uno.txt");
        writer.write_string("");
        writer.write_string("startup");
        let request = build_request(XFCE_NAME, "DisplayFolderAndSelect", "ssss", &writer.buf)
            .unwrap()
            .unwrap();
        assert_eq!(
            request,
            Request::ShowItems(vec![PathBuf::from("/tmp/Carpeta Uno/archivo%20uno.txt")])
        );
    }

    #[test]
    fn uri_to_path_decodes_local_files_and_rejects_remote() {
        assert_eq!(
            uri_to_path("file:///tmp/a%20b/%C3%B1.txt"),
            Some(PathBuf::from("/tmp/a b/ñ.txt"))
        );
        assert_eq!(
            uri_to_path("file://localhost/tmp/uno.txt"),
            Some(PathBuf::from("/tmp/uno.txt"))
        );
        assert_eq!(
            uri_to_path("/tmp/plano.txt"),
            Some(PathBuf::from("/tmp/plano.txt"))
        );
        assert_eq!(uri_to_path("https://example.com/a"), None);
        assert_eq!(uri_to_path("file://remoto/tmp/a"), None);
    }

    fn hex_bytes(hex: &str) -> Vec<u8> {
        let hex = hex.trim();
        assert!(hex.len().is_multiple_of(2));
        (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn decodes_portal_open_file_call_and_skips_filters() {
        let body = hex_bytes(
            "320000002f6f72672f667265656465736b746f702f706f7274616c2f6465736b746f702f726571756573742f315f34322f746f6b656e00001b0000006f72672e6c6f63616c73656e642e6c6f63616c73656e645f617070000000000000000000090000004f70656e2046696c65000000eb000000000000000c0000006163636570745f6c6162656c00017300040000004f70656e00000000080000006d756c7469706c65000162000100000000000000090000006469726563746f727900016200000000000000000e00000063757272656e745f666f6c6465720002617900000b0000002f686f6d652f7370696e00000c00000063757272656e745f6e616d650001730005000000612e7478740000000700000066696c746572730009612873612875732929000033000000000000000400000054657874000000002300000000000000050000002a2e747874000000010000000a000000746578742f706c61696e00",
        );
        let (handle, app_id, parent, title, options) = decode_portal_call(&body).unwrap();
        assert_eq!(handle, "/org/freedesktop/portal/desktop/request/1_42/token");
        assert_eq!(app_id, "org.localsend.localsend_app");
        assert_eq!(parent, "");
        assert_eq!(title, "Open File");
        assert_eq!(options.accept_label.as_deref(), Some("Open"));
        assert!(options.multiple);
        assert!(!options.directory);
        assert_eq!(options.current_folder, Some(PathBuf::from("/home/spin")));
        assert_eq!(options.current_name.as_deref(), Some("a.txt"));
        assert!(options.files.is_empty());
    }

    #[test]
    fn decodes_portal_save_file_call_with_files() {
        let body = hex_bytes(
            "310000002f6f72672f667265656465736b746f702f706f7274616c2f6465736b746f702f726571756573742f315f34332f746f6b32000000140000006f72672e6368726f6d69756d2e54686f7269756d00000000070000007831313a3132330009000000536176652046696c65000000b4000000000000000c0000006163636570745f6c6162656c000173000700000047756172646172000e00000063757272656e745f666f6c646572000261790000150000002f686f6d652f7370696e2f44657363617267617300000000000000000c00000063757272656e745f6e616d650001730011000000696e666f726d652066696e616c2e706466000000000000000500000066696c65730003616179000018000000080000006f6e652e7478740008000000646f732e74787400",
        );
        let (handle, app_id, parent, title, options) = decode_portal_call(&body).unwrap();
        assert_eq!(handle, "/org/freedesktop/portal/desktop/request/1_43/tok2");
        assert_eq!(app_id, "org.chromium.Thorium");
        assert_eq!(parent, "x11:123");
        assert_eq!(title, "Save File");
        assert_eq!(options.accept_label.as_deref(), Some("Guardar"));
        assert_eq!(
            options.current_folder,
            Some(PathBuf::from("/home/spin/Descargas"))
        );
        assert_eq!(options.current_name.as_deref(), Some("informe final.pdf"));
        assert_eq!(
            options.files,
            vec!["one.txt".to_string(), "dos.txt".to_string()]
        );
    }

    #[test]
    fn encodes_portal_picker_reply_like_jeepney() {
        let body = picker_reply_body(
            0,
            &["file:///tmp/a b".to_string(), "file:///tmp/c".to_string()],
        );
        assert_eq!(
            body,
            hex_bytes(
                "000000003a00000004000000757269730002617300000000260000000f00000066696c653a2f2f2f746d702f612062000d00000066696c653a2f2f2f746d702f6300"
            )
        );
        assert_eq!(picker_reply_body(1, &[]), hex_bytes("0100000000000000"));
    }
}
