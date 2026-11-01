use crate::{
    application::{assistant, assisted_input::InputFormat},
    database::Database,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tauri::{AppHandle, Manager};

const MAX_MESSAGE_BYTES: usize = 2 * 1024 * 1024;
const INTERNAL_PROTOCOL: &str = "ebi-kaikei-mcp-bridge-v1";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatus {
    pub running: bool,
    pub connection_file: Option<String>,
    pub executable_path: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConnectionInfo {
    pub protocol: String,
    pub port: u16,
    pub token: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct BridgeRequest {
    token: String,
    method: String,
    #[serde(default)]
    params: Value,
}

struct BridgeHandle {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    connection_file: PathBuf,
    executable_path: String,
}

#[derive(Default)]
pub struct BridgeState {
    handle: Mutex<Option<BridgeHandle>>,
}

impl BridgeState {
    pub fn status(&self) -> BridgeStatus {
        let current = self.handle.lock().ok().and_then(|handle| {
            handle.as_ref().map(|handle| {
                (
                    handle.connection_file.to_string_lossy().into_owned(),
                    handle.executable_path.clone(),
                )
            })
        });
        let executable_path = std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        match current {
            Some((connection_file, executable_path)) => BridgeStatus {
                running: true,
                args: vec![
                    "--mcp-stdio".to_owned(),
                    "--connection-file".to_owned(),
                    connection_file.clone(),
                ],
                connection_file: Some(connection_file),
                executable_path,
            },
            None => BridgeStatus {
                running: false,
                connection_file: None,
                executable_path,
                args: Vec::new(),
            },
        }
    }

    pub fn enable(&self, app: AppHandle, app_data_dir: &Path) -> Result<BridgeStatus, String> {
        let mut handle = self
            .handle
            .lock()
            .map_err(|_| "MCP bridge state is unavailable".to_owned())?;
        if handle.is_some() {
            drop(handle);
            return Ok(self.status());
        }
        let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
            .map_err(|_| "Could not start the local MCP bridge".to_owned())?;
        let port = listener
            .local_addr()
            .map_err(|_| "Could not read the local MCP bridge address".to_owned())?
            .port();
        if port == 53_317 {
            return Err("The selected local port is reserved for LocalSend".to_owned());
        }
        listener
            .set_nonblocking(true)
            .map_err(|_| "Could not configure the local MCP bridge".to_owned())?;
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let connection_file = app_data_dir.join("assistant-mcp-connection.json");
        write_connection_file(&connection_file, port, &token)?;
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("ebi-kaikei-mcp-bridge".to_owned())
            .spawn(move || {
                while !worker_stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => serve_client(stream, &app, &token),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(100))
                        }
                        Err(_) => thread::sleep(Duration::from_millis(250)),
                    }
                }
            })
            .map_err(|_| {
                let _ = fs::remove_file(&connection_file);
                "Could not start the local MCP bridge".to_owned()
            })?;
        let executable_path = std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        *handle = Some(BridgeHandle {
            stop,
            worker: Some(worker),
            connection_file,
            executable_path,
        });
        drop(handle);
        Ok(self.status())
    }

    pub fn disable(&self) -> Result<BridgeStatus, String> {
        let mut handle = self
            .handle
            .lock()
            .map_err(|_| "MCP bridge state is unavailable".to_owned())?;
        if let Some(mut current) = handle.take() {
            current.stop.store(true, Ordering::Release);
            if let Some(worker) = current.worker.take() {
                let _ = worker.join();
            }
            let _ = fs::remove_file(&current.connection_file);
        }
        drop(handle);
        Ok(self.status())
    }
}

impl Drop for BridgeHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = fs::remove_file(&self.connection_file);
    }
}

fn write_connection_file(path: &Path, port: u16, token: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "App data directory is unavailable".to_owned())?;
    fs::create_dir_all(parent).map_err(|_| "Could not prepare local MCP settings".to_owned())?;
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let content =
        serde_json::to_vec(&json!({"protocol":INTERNAL_PROTOCOL,"port":port,"token":token}))
            .map_err(|_| "Could not encode local MCP settings".to_owned())?;
    fs::write(&temporary, content).map_err(|_| "Could not write local MCP settings".to_owned())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))
            .map_err(|_| "Could not protect local MCP settings".to_owned())?;
    }
    if let Err(_) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err("Could not activate local MCP settings".to_owned());
    }
    Ok(())
}

fn serve_client(mut stream: TcpStream, app: &AppHandle, token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let reader = BufReader::new(&mut stream);
    let mut line = Vec::new();
    if reader
        .take((MAX_MESSAGE_BYTES + 1) as u64)
        .read_until(b'\n', &mut line)
        .is_err()
        || line.len() > MAX_MESSAGE_BYTES
    {
        return;
    }
    let request: BridgeRequest = match serde_json::from_slice(&line) {
        Ok(request) => request,
        Err(_) => {
            write_response(&mut stream, &json!({"error":"Invalid bridge request"}));
            return;
        }
    };
    if !constant_time_eq(&request.token, token) {
        write_response(&mut stream, &json!({"error":"Unauthorized"}));
        return;
    }
    let response = dispatch(app, &request.method, request.params);
    write_response(&mut stream, &response);
}

fn write_response(stream: &mut TcpStream, response: &Value) {
    if let Ok(mut bytes) = serde_json::to_vec(response) {
        if bytes.len() <= MAX_MESSAGE_BYTES {
            bytes.push(b'\n');
            let _ = stream.write_all(&bytes);
        }
    }
}

fn dispatch(app: &AppHandle, method: &str, params: Value) -> Value {
    match method {
        "tools/list" => json!({"tools":mcp_tools()}),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return json!({"error":"Tool name is required"});
            };
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_mcp_tool(app, name, &arguments) {
                Ok(value) => {
                    json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value,"isError":false})
                }
                Err(error) => json!({"content":[{"type":"text","text":error}],"isError":true}),
            }
        }
        _ => json!({"error":"Unsupported bridge method"}),
    }
}

fn call_mcp_tool(app: &AppHandle, name: &str, arguments: &Value) -> Result<Value, String> {
    let database = app.state::<Database>().inner().clone();
    let state = app.state::<assistant::AssistantState>();
    match name {
        "list_books" => serde_json::to_value(
            assistant::list_books(&database).map_err(|error| error.to_string())?,
        )
        .map_err(|_| "Could not encode book list".to_owned()),
        "get_assisted_input_schema" => Ok(assistant::assisted_input_schema()),
        "list_accounts" => {
            let book = required_string(arguments, "bookId")?;
            serde_json::to_value(
                assistant::list_accounts(&database, book).map_err(|error| error.to_string())?,
            )
            .map_err(|_| "Could not encode account list".to_owned())
        }
        "list_tax_codes" => {
            let date = required_string(arguments, "transactionDate")?;
            let locale = arguments
                .get("locale")
                .and_then(Value::as_str)
                .unwrap_or("ja");
            serde_json::to_value(
                assistant::list_tax_codes(&database, date, locale)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|_| "Could not encode tax code list".to_owned())
        }
        "search_draft_entries" => {
            let book = required_string(arguments, "bookId")?;
            let query = required_string(arguments, "query")?;
            let limit = arguments
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .min(50) as usize;
            serde_json::to_value(
                assistant::search_drafts(&database, book, query, limit)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|_| "Could not encode draft search results".to_owned())
        }
        "inspect_evidence_file" => {
            let settings =
                assistant::get_settings(&database.path).map_err(|error| error.to_string())?;
            let path = required_string(arguments, "path")?;
            serde_json::to_value(
                assistant::inspect_evidence(&settings, path).map_err(|error| error.to_string())?,
            )
            .map_err(|_| "Could not encode evidence information".to_owned())
        }
        "preview_assisted_input" => {
            let book = required_string(arguments, "bookId")?;
            let format = match required_string(arguments, "format")? {
                "json" => InputFormat::Json,
                "csv" => InputFormat::Csv,
                _ => return Err("Format must be json or csv".to_owned()),
            };
            let content = required_string(arguments, "content")?;
            let settings =
                assistant::get_settings(&database.path).map_err(|error| error.to_string())?;
            let connection = database
                .connection
                .lock()
                .map_err(|error| error.to_string())?;
            let preview = state
                .previews
                .preview_for_database(
                    &database,
                    &connection,
                    book,
                    format,
                    content,
                    &settings.allowed_roots,
                )
                .map_err(|error| error.to_string())?;
            serde_json::to_value(preview).map_err(|_| "Could not encode journal preview".to_owned())
        }
        "commit_assisted_input" => {
            let book = required_string(arguments, "bookId")?;
            let token = required_string(arguments, "token")?;
            let settings =
                assistant::get_settings(&database.path).map_err(|error| error.to_string())?;
            let result = state
                .previews
                .commit_for_token(book, token, &settings.allowed_roots)
                .map_err(|error| error.to_string())?;
            serde_json::to_value(result).map_err(|_| "Could not encode import result".to_owned())
        }
        _ => Err("Unknown MCP tool".to_owned()),
    }
}

fn required_string<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty() && text.len() <= MAX_MESSAGE_BYTES)
        .ok_or_else(|| format!("{key} is required"))
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.as_bytes()
        .iter()
        .zip(right.as_bytes())
        .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

pub fn mcp_tools() -> Vec<Value> {
    vec![
        tool("list_books", "List active accounting books.", json!({"type":"object","properties":{},"additionalProperties":false}), true),
        tool("get_assisted_input_schema", "Get the full bounded version 1 journal input schema before creating JSON for preview_assisted_input.", json!({"type":"object","properties":{},"additionalProperties":false}), true),
        tool("list_accounts", "List active account codes for an accounting book.", json!({"type":"object","properties":{"bookId":{"type":"string"}},"required":["bookId"],"additionalProperties":false}), true),
        tool("list_tax_codes", "List effective tax codes for a date.", json!({"type":"object","properties":{"transactionDate":{"type":"string"},"locale":{"type":"string","enum":["ja","en"]}},"required":["transactionDate"],"additionalProperties":false}), true),
        tool("search_draft_entries", "Search draft journal descriptions for context.", json!({"type":"object","properties":{"bookId":{"type":"string"},"query":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":50}},"required":["bookId","query"],"additionalProperties":false}), true),
        tool("inspect_evidence_file", "Read metadata for a file inside an explicitly allowed evidence folder.", json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"],"additionalProperties":false}), true),
        tool("preview_assisted_input", "Validate journal JSON or CSV and show a preview. For JSON, call get_assisted_input_schema first. This creates no journal records.", json!({"type":"object","properties":{"bookId":{"type":"string"},"format":{"type":"string","enum":["json","csv"]},"content":{"type":"string"}},"required":["bookId","format","content"],"additionalProperties":false}), true),
        tool("commit_assisted_input", "Save a previously reviewed preview as draft entries and link evidence files. Never posts entries.", json!({"type":"object","properties":{"bookId":{"type":"string"},"token":{"type":"string"}},"required":["bookId","token"],"additionalProperties":false}), false),
    ]
}

fn tool(name: &str, description: &str, input_schema: Value, read_only: bool) -> Value {
    json!({"name":name,"description":description,"inputSchema":input_schema,"annotations":{"readOnlyHint":read_only,"destructiveHint":false,"idempotentHint":read_only,"openWorldHint":false}})
}

pub fn read_connection_info(path: &Path) -> Result<ConnectionInfo, String> {
    let metadata =
        fs::metadata(path).map_err(|_| "MCP bridge is not enabled in EBI Kaikei".to_owned())?;
    if metadata.len() > 4096 || !metadata.is_file() {
        return Err("Invalid MCP bridge connection file".to_owned());
    }
    let info: ConnectionInfo = serde_json::from_slice(
        &fs::read(path).map_err(|_| "Could not read MCP bridge settings".to_owned())?,
    )
    .map_err(|_| "Invalid MCP bridge connection file".to_owned())?;
    if info.protocol != INTERNAL_PROTOCOL
        || info.port == 0
        || info.port == 53_317
        || info.token.len() != 64
        || !info.token.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("Invalid MCP bridge connection file".to_owned());
    }
    Ok(info)
}

pub fn call_bridge(info: &ConnectionInfo, method: &str, params: Value) -> Result<Value, String> {
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), info.port),
        Duration::from_secs(3),
    )
    .map_err(|_| {
        "Could not reach the EBI Kaikei app. Start the app and enable MCP in Settings".to_owned()
    })?;
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .map_err(|_| "Could not configure MCP bridge".to_owned())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|_| "Could not configure MCP bridge".to_owned())?;
    let body = serde_json::to_vec(&json!({"token":info.token,"method":method,"params":params}))
        .map_err(|_| "Could not encode MCP request".to_owned())?;
    if body.len() > MAX_MESSAGE_BYTES {
        return Err("MCP request exceeds the size limit".to_owned());
    }
    stream
        .write_all(&body)
        .and_then(|_| stream.write_all(b"\n"))
        .map_err(|_| "Could not send MCP request".to_owned())?;
    let mut response = Vec::new();
    BufReader::new(stream)
        .take((MAX_MESSAGE_BYTES + 1) as u64)
        .read_until(b'\n', &mut response)
        .map_err(|_| "Could not read MCP response".to_owned())?;
    if response.len() > MAX_MESSAGE_BYTES {
        return Err("MCP response exceeds the size limit".to_owned());
    }
    let value: Value = serde_json::from_slice(&response)
        .map_err(|_| "MCP bridge returned an invalid response".to_owned())?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return Err(error.to_owned());
    }
    Ok(value)
}

pub fn run_stdio(connection_file: &Path) -> Result<(), String> {
    let info = read_connection_info(connection_file)?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut input = stdin.lock();
    let mut output = stdout.lock();
    loop {
        let mut line = Vec::new();
        let bytes = (&mut input)
            .take((MAX_MESSAGE_BYTES + 1) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|_| "Could not read MCP input".to_owned())?;
        if bytes == 0 {
            return Ok(());
        }
        if line.len() > MAX_MESSAGE_BYTES {
            return Err("MCP request exceeds the 2 MiB limit".to_owned());
        }
        let request = match parse_stdio_line(&line) {
            Ok(request) => request,
            Err(reply) => {
                serde_json::to_writer(&mut output, &reply)
                    .map_err(|_| "Could not write MCP response".to_owned())?;
                output
                    .write_all(b"\n")
                    .and_then(|_| output.flush())
                    .map_err(|_| "Could not flush MCP response".to_owned())?;
                continue;
            }
        };
        let Some(reply) = handle_stdio_request(&info, request) else {
            continue;
        };
        serde_json::to_writer(&mut output, &reply)
            .map_err(|_| "Could not write MCP response".to_owned())?;
        output
            .write_all(b"\n")
            .and_then(|_| output.flush())
            .map_err(|_| "Could not flush MCP response".to_owned())?;
    }
}

fn parse_stdio_line(line: &[u8]) -> Result<Value, Value> {
    serde_json::from_slice(line).map_err(|_| rpc_error(Value::Null, -32700, "Parse error"))
}

fn handle_stdio_request(info: &ConnectionInfo, request: Value) -> Option<Value> {
    let Some(object) = request.as_object() else {
        return Some(rpc_error(Value::Null, -32600, "Invalid Request"));
    };
    let id = object.get("id").cloned();
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return Some(rpc_error(
            id.unwrap_or(Value::Null),
            -32600,
            "Invalid Request",
        ));
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(rpc_error(
            id.unwrap_or(Value::Null),
            -32600,
            "Invalid Request",
        ));
    }
    if method.is_empty() {
        return Some(rpc_error(
            id.unwrap_or(Value::Null),
            -32600,
            "Invalid Request",
        ));
    }
    if method.starts_with("notifications/") && id.is_none() {
        return None;
    }
    let Some(id) = id else {
        return Some(rpc_error(Value::Null, -32600, "Invalid Request"));
    };
    if id.is_null() || !(id.is_string() || id.is_number()) {
        return Some(rpc_error(Value::Null, -32600, "Invalid Request"));
    }
    let params = object.get("params").cloned().unwrap_or_else(|| json!({}));
    Some(match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-11-25");
            let version = if matches!(requested, "2025-11-25" | "2024-11-05") {
                requested
            } else {
                "2025-11-25"
            };
            json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"ebi-kaikei","version":env!("CARGO_PKG_VERSION")},"instructions":"For JSON journal input, call get_assisted_input_schema first, then preview and explicitly confirm commit."}})
        }
        "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
        "tools/list" => match call_bridge(info, "tools/list", json!({})) {
            Ok(result) => {
                json!({"jsonrpc":"2.0","id":id,"result":{"tools":result.get("tools").cloned().unwrap_or_else(|| json!([]))}})
            }
            Err(error) => rpc_error(id, -32000, &error),
        },
        "tools/call" => match call_bridge(info, "tools/call", params) {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err(error) => rpc_error(id, -32000, &error),
        },
        _ => rpc_error(id, -32601, "Method not found"),
    })
}

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_comparison_accepts_only_the_exact_high_entropy_secret() {
        assert!(constant_time_eq("secret-123", "secret-123"));
        assert!(!constant_time_eq("secret-123", "secret-124"));
        assert!(!constant_time_eq("short", "secret-123"));
    }

    #[test]
    fn mutations_are_not_marked_read_only() {
        let tools = mcp_tools();
        let commit = tools
            .iter()
            .find(|tool| tool["name"] == "commit_assisted_input")
            .unwrap();
        assert_eq!(commit["annotations"]["readOnlyHint"], false);
        assert_eq!(commit["annotations"]["destructiveHint"], false);
        let preview = tools
            .iter()
            .find(|tool| tool["name"] == "preview_assisted_input")
            .unwrap();
        assert_eq!(preview["annotations"]["readOnlyHint"], true);
    }

    #[test]
    fn schema_tool_publishes_the_versioned_journal_envelope() {
        let tools = mcp_tools();
        let schema_tool = tools
            .iter()
            .find(|tool| tool["name"] == "get_assisted_input_schema")
            .unwrap();
        let schema = assistant::assisted_input_schema();
        assert_eq!(schema_tool["inputSchema"]["additionalProperties"], false);
        assert_eq!(schema["properties"]["version"]["const"], 1);
        assert_eq!(schema["properties"]["entries"]["maxItems"], 100);
        assert!(schema["properties"]["links"]["items"]["properties"]
            .get("attachmentPaths")
            .is_some());
        let preview = tools
            .iter()
            .find(|tool| tool["name"] == "preview_assisted_input")
            .unwrap();
        assert!(preview["description"]
            .as_str()
            .unwrap()
            .contains("get_assisted_input_schema"));
    }

    #[test]
    fn initialize_selects_a_supported_protocol_for_an_unknown_version() {
        let info = ConnectionInfo {
            protocol: INTERNAL_PROTOCOL.to_owned(),
            port: 1234,
            token: "a".repeat(64),
        };
        let response = handle_stdio_request(&info, json!({"jsonrpc":"2.0","id":7,"method":"initialize","params":{"protocolVersion":"2099-01-01"}})).unwrap();
        assert_eq!(response["result"]["protocolVersion"], "2025-11-25");
    }

    #[test]
    fn invalid_and_notification_requests_are_handled_without_connecting_to_the_bridge() {
        let info = ConnectionInfo {
            protocol: INTERNAL_PROTOCOL.to_owned(),
            port: 1234,
            token: "a".repeat(64),
        };
        let malformed_shape = handle_stdio_request(&info, json!({"jsonrpc":"2.0","id":1})).unwrap();
        assert_eq!(malformed_shape["error"]["code"], -32600);
        let invalid_id =
            handle_stdio_request(&info, json!({"jsonrpc":"2.0","id":null,"method":"ping"}))
                .unwrap();
        assert_eq!(invalid_id["error"]["code"], -32600);
        assert!(handle_stdio_request(
            &info,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .is_none());
    }

    #[test]
    fn malformed_json_gets_parse_error_and_can_be_followed_by_a_valid_request() {
        assert_eq!(
            parse_stdio_line(b"{broken").unwrap_err()["error"]["code"],
            -32700
        );
        let request =
            parse_stdio_line(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}").unwrap();
        let info = ConnectionInfo {
            protocol: INTERNAL_PROTOCOL.to_owned(),
            port: 1234,
            token: "a".repeat(64),
        };
        assert_eq!(
            handle_stdio_request(&info, request).unwrap()["result"],
            json!({})
        );
    }
}
