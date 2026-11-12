#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == "--mcp-stdio") {
        let connection_flag = args.next();
        let connection_file = args.next().map(std::path::PathBuf::from);
        let result = match (connection_flag, connection_file) {
            (Some(flag), Some(path)) if flag == "--connection-file" && args.next().is_none() => {
                ebi_kaikei_lib::application::mcp_bridge::run_stdio(&path)
            }
            _ => Err("Usage: ebi-kaikei --mcp-stdio --connection-file <path>".to_owned()),
        };
        if let Err(error) = result {
            eprintln!("EBI Kaikei MCP server: {error}");
            std::process::exit(1);
        }
        return;
    }
    ebi_kaikei_lib::run();
}
