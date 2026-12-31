use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::thread;
use std::time::Duration;

const LAYOUT_FILE: &str = "agentlang-presentation.json";
const LIVE_VIEW_PATH: &str = "/__agentlang/view";
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;

struct ViewSource {
    project: al_core::Project,
    notes: Vec<al_hum::Note>,
    snapshot: al_core::ProjectSnapshot,
    sidecar: PathBuf,
}

struct Request {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

enum RequestError {
    Malformed,
    TooLarge,
    Io(std::io::Error),
}

struct SaveLayoutFailure {
    status: &'static str,
    content_type: &'static str,
    message: String,
}

pub fn serve(project_path: &Path) -> Result<(), String> {
    let source = load_view_source(project_path)?;
    let listener = start_local_server()?;
    let authority = listener
        .local_addr()
        .map_err(|error| format!("cannot get local viewer address: {error}"))?
        .to_string();
    let url = format!("http://{authority}{LIVE_VIEW_PATH}");
    announce_viewer(&url, &source.sidecar)?;
    #[cfg(target_os = "linux")]
    if has_graphical_session() {
        return serve_embedded(listener, source, authority, &url);
    }
    serve_connections(listener, &source, &authority)
}

fn load_view_source(project_path: &Path) -> Result<ViewSource, String> {
    let project = al_core::load_project(project_path).map_err(|error| error.to_string())?;
    let notes = al_hum::load_notes(&project).map_err(|error| error.to_string())?;
    let snapshot = al_core::project_snapshot(&project)
        .map_err(|error| format!("cannot build view snapshot: {error}"))?;
    let sidecar = sidecar_path(project_path)?;
    read_layout(&sidecar)?;
    Ok(ViewSource {
        project,
        notes,
        snapshot,
        sidecar,
    })
}

fn start_local_server() -> Result<TcpListener, String> {
    TcpListener::bind("127.0.0.1:0").map_err(|error| format!("cannot start local viewer: {error}"))
}

fn announce_viewer(url: &str, sidecar: &Path) -> Result<(), String> {
    println!("AgentLang viewer: {url}");
    println!("Node positions save automatically to {}", sidecar.display());
    std::io::stdout()
        .flush()
        .map_err(|error| format!("cannot announce local viewer: {error}"))
}

fn serve_connections(
    listener: TcpListener,
    source: &ViewSource,
    authority: &str,
) -> Result<(), String> {
    loop {
        let (mut stream, _) = listener
            .accept()
            .map_err(|error| format!("viewer connection failed: {error}"))?;
        if let Err(error) = serve_connection(&mut stream, source, authority) {
            eprintln!("viewer request failed: {error}");
        }
    }
}

fn sidecar_path(project_path: &Path) -> Result<PathBuf, String> {
    let root = if project_path.is_dir() {
        project_path
    } else {
        project_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    };
    let root = root
        .canonicalize()
        .map_err(|error| format!("cannot resolve project directory: {error}"))?;
    Ok(root.join(LAYOUT_FILE))
}

fn read_layout(path: &Path) -> Result<al_view::PresentationLayout, String> {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(al_view::PresentationLayout::default());
        }
        Err(error) => {
            return Err(format!(
                "cannot read presentation layout {}: {error}",
                path.display()
            ));
        }
    };
    al_view::PresentationLayout::parse_json(&source)
        .map_err(|error| format!("invalid presentation layout {}: {error}", path.display()))
}

#[cfg(target_os = "linux")]
fn has_graphical_session() -> bool {
    has_graphical_display(std::env::var_os("DISPLAY").as_deref())
        || has_graphical_display(std::env::var_os("WAYLAND_DISPLAY").as_deref())
}

#[cfg(target_os = "linux")]
fn has_graphical_display(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

#[cfg(target_os = "linux")]
fn serve_embedded(
    listener: TcpListener,
    source: ViewSource,
    authority: String,
    url: &str,
) -> Result<(), String> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let server_shutdown = Arc::clone(&shutdown);
    let server = thread::Builder::new()
        .name("agentlang-view-http".to_owned())
        .spawn(move || serve_until_closed(listener, source, authority, &server_shutdown))
        .map_err(|error| format!("cannot start local viewer server: {error}"))?;
    let view_result = crate::embedded_view::open(url);
    shutdown.store(true, Ordering::Release);
    let server_result = server
        .join()
        .map_err(|_| "local viewer server thread stopped unexpectedly".to_owned())?;
    view_result?;
    server_result
}

#[cfg(target_os = "linux")]
fn serve_until_closed(
    listener: TcpListener,
    source: ViewSource,
    authority: String,
    shutdown: &AtomicBool,
) -> Result<(), String> {
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("cannot configure local viewer server: {error}"))?;
    while !shutdown.load(Ordering::Acquire) {
        serve_next_connection(&listener, &source, &authority)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn serve_next_connection(
    listener: &TcpListener,
    source: &ViewSource,
    authority: &str,
) -> Result<(), String> {
    match listener.accept() {
        Ok((mut stream, _)) => {
            if let Err(error) = serve_connection(&mut stream, source, authority) {
                eprintln!("viewer request failed: {error}");
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
            thread::sleep(Duration::from_millis(25));
            Ok(())
        }
        Err(error) => Err(format!("viewer connection failed: {error}")),
    }
}

fn serve_connection(
    stream: &mut TcpStream,
    source: &ViewSource,
    authority: &str,
) -> Result<(), String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| format!("cannot configure viewer connection: {error}"))?;
    let request = match read_request(stream) {
        Ok(request) => request,
        Err(error) => return respond_request_error(stream, error),
    };
    route_request(stream, &request, source, authority)
}

fn respond_request_error(stream: &mut TcpStream, error: RequestError) -> Result<(), String> {
    match error {
        RequestError::TooLarge => respond(
            stream,
            "413 Payload Too Large",
            "text/plain",
            b"Request too large",
        ),
        RequestError::Malformed => respond(
            stream,
            "400 Bad Request",
            "text/plain",
            b"Malformed request",
        ),
        RequestError::Io(error) => Err(format!("cannot read viewer request: {error}")),
    }
}

fn route_request(
    stream: &mut TcpStream,
    request: &Request,
    source: &ViewSource,
    authority: &str,
) -> Result<(), String> {
    if request.headers.get("host").map(String::as_str) != Some(authority) {
        return respond(stream, "403 Forbidden", "text/plain", b"Invalid host");
    }
    match (request.method.as_str(), request.target.as_str()) {
        ("GET", LIVE_VIEW_PATH) => send_view_page(stream, source),
        ("PUT", "/__agentlang/layout") => save_layout_request(stream, request, source, authority),
        _ => respond(stream, "404 Not Found", "text/plain", b"Not found"),
    }
}

fn send_view_page(stream: &mut TcpStream, source: &ViewSource) -> Result<(), String> {
    let layout = match read_layout(&source.sidecar) {
        Ok(layout) => layout,
        Err(error) => {
            return respond(
                stream,
                "500 Internal Server Error",
                "text/plain",
                error.as_bytes(),
            );
        }
    };
    let page =
        al_view::render_with_layout(&source.project, &source.snapshot, &source.notes, &layout);
    respond(
        stream,
        "200 OK",
        "text/html; charset=utf-8",
        page.as_bytes(),
    )
}

fn save_layout_request(
    stream: &mut TcpStream,
    request: &Request,
    source: &ViewSource,
    authority: &str,
) -> Result<(), String> {
    let layout = match validate_save_request(request, authority) {
        Ok(layout) => layout,
        Err(failure) => return respond_save_failure(stream, failure),
    };
    write_saved_layout(stream, &source.sidecar, &layout)
}

fn validate_save_request(
    request: &Request,
    authority: &str,
) -> Result<al_view::PresentationLayout, SaveLayoutFailure> {
    if !has_expected_origin(request, authority) {
        return Err(SaveLayoutFailure {
            status: "403 Forbidden",
            content_type: "text/plain",
            message: "Invalid origin".to_owned(),
        });
    }
    if !has_json_content_type(request) {
        return Err(SaveLayoutFailure {
            status: "415 Unsupported Media Type",
            content_type: "text/plain",
            message: "Expected JSON".to_owned(),
        });
    }
    parse_layout_body(&request.body).map_err(|message| SaveLayoutFailure {
        status: "400 Bad Request",
        content_type: "text/plain; charset=utf-8",
        message,
    })
}

fn respond_save_failure(stream: &mut TcpStream, failure: SaveLayoutFailure) -> Result<(), String> {
    respond(
        stream,
        failure.status,
        failure.content_type,
        failure.message.as_bytes(),
    )
}

fn write_saved_layout(
    stream: &mut TcpStream,
    sidecar: &Path,
    layout: &al_view::PresentationLayout,
) -> Result<(), String> {
    if let Err(error) = write_layout(sidecar, layout) {
        return respond(
            stream,
            "500 Internal Server Error",
            "text/plain; charset=utf-8",
            error.as_bytes(),
        );
    }
    respond(stream, "204 No Content", "application/json", b"")
}

fn has_expected_origin(request: &Request, authority: &str) -> bool {
    let expected = format!("http://{authority}");
    request.headers.get("origin").map(String::as_str) == Some(expected.as_str())
}

fn has_json_content_type(request: &Request) -> bool {
    request.headers.get("content-type").is_some_and(|value| {
        value.split(';').next().unwrap_or_default().trim() == "application/json"
    })
}

fn parse_layout_body(body: &[u8]) -> Result<al_view::PresentationLayout, String> {
    let source = std::str::from_utf8(body)
        .map_err(|_| "presentation layout is not valid UTF-8".to_owned())?;
    al_view::PresentationLayout::parse_json(source)
}

fn write_layout(path: &Path, layout: &al_view::PresentationLayout) -> Result<(), String> {
    let file_name = path
        .file_name()
        .ok_or_else(|| "presentation sidecar has no file name".to_owned())?
        .to_string_lossy();
    let temporary = path.with_file_name(format!("{file_name}.tmp-{}", std::process::id()));
    std::fs::write(&temporary, layout.to_json())
        .map_err(|error| format!("cannot write presentation sidecar: {error}"))?;
    std::fs::rename(&temporary, path)
        .map_err(|error| format!("cannot replace presentation sidecar: {error}"))
}

fn read_request(stream: &mut TcpStream) -> Result<Request, RequestError> {
    let mut reader = BufReader::new(stream);
    let mut consumed = 0;
    let request_line = read_limited_line(&mut reader, &mut consumed)?;
    let (method, target) = parse_request_line(&request_line)?;
    let headers = read_headers(&mut reader, &mut consumed)?;
    let body = read_body(&mut reader, &headers)?;
    Ok(Request {
        method,
        target,
        headers,
        body,
    })
}

fn read_headers(
    reader: &mut BufReader<&mut TcpStream>,
    consumed: &mut usize,
) -> Result<BTreeMap<String, String>, RequestError> {
    let mut headers = BTreeMap::new();
    loop {
        let line = read_limited_line(reader, consumed)?;
        if line == "\r\n" {
            return Ok(headers);
        }
        let (name, value) = line
            .trim_end()
            .split_once(':')
            .ok_or(RequestError::Malformed)?;
        let name = name.trim().to_ascii_lowercase();
        if name.is_empty() || headers.insert(name, value.trim().to_owned()).is_some() {
            return Err(RequestError::Malformed);
        }
    }
}

fn read_limited_line(
    reader: &mut BufReader<&mut TcpStream>,
    consumed: &mut usize,
) -> Result<String, RequestError> {
    let mut line = String::new();
    let read = reader.read_line(&mut line).map_err(RequestError::Io)?;
    if read == 0 {
        return Err(RequestError::Malformed);
    }
    *consumed += read;
    if *consumed > MAX_HEADER_BYTES {
        return Err(RequestError::TooLarge);
    }
    Ok(line)
}

fn parse_request_line(line: &str) -> Result<(String, String), RequestError> {
    let mut fields = line.split_whitespace();
    let method = fields.next().ok_or(RequestError::Malformed)?;
    let target = fields.next().ok_or(RequestError::Malformed)?;
    let version = fields.next().ok_or(RequestError::Malformed)?;
    if fields.next().is_some() || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return Err(RequestError::Malformed);
    }
    Ok((method.to_owned(), target.to_owned()))
}

fn read_body(
    reader: &mut BufReader<&mut TcpStream>,
    headers: &BTreeMap<String, String>,
) -> Result<Vec<u8>, RequestError> {
    if headers.contains_key("transfer-encoding") {
        return Err(RequestError::Malformed);
    }
    let body_length = headers
        .get("content-length")
        .map(|length| length.parse::<usize>().map_err(|_| RequestError::Malformed))
        .transpose()?
        .unwrap_or(0);
    if body_length > MAX_BODY_BYTES {
        return Err(RequestError::TooLarge);
    }
    let mut body = vec![0; body_length];
    reader.read_exact(&mut body).map_err(RequestError::Io)?;
    Ok(body)
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> Result<(), String> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        body.len()
    )
    .and_then(|()| stream.write_all(body))
    .map_err(|error| format!("cannot send viewer response: {error}"))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::has_graphical_display;
    use std::ffi::OsStr;

    #[test]
    fn empty_display_variables_do_not_select_embedded_view() {
        assert!(!has_graphical_display(Some(OsStr::new(""))));
        assert!(!has_graphical_display(None));
        assert!(has_graphical_display(Some(OsStr::new(":0"))));
    }
}
